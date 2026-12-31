//! Remote Keyboard + Touchpad (`KB+PAD`) input injection backend for Windows.
//!
//! Translates authenticated [`HidEvent`] packets and [`ControlMessage::InputText`] strings into
//! bounded, safety-checked Win32 `SendInput` events while tracking every synthetically held
//! mouse button and scan-code key so disconnecting or dropping the session cleanly releases all
//! held inputs (`Drop::release_all`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use nectada_proto::{HidButton, HidEvent, TouchPhase, MAX_INPUT_TEXT_CHARS};
use parking_lot::RwLock;

use crate::display::MonitorRect;

/// Maximum number of simultaneously held synthetic keyboard keys tracked per session.
pub const MAX_HELD_KEYS: usize = 16;
/// Maximum simultaneous native touch contacts injected onto Extended Display.
pub const MAX_TOUCH_CONTACTS: usize = 5;
/// Maximum clamped relative pointer delta per `MouseMove` event.
pub const MAX_MOUSE_DELTA: i16 = 2048;
/// Maximum clamped wheel delta per `MouseWheel` event.
pub const MAX_WHEEL_DELTA: i16 = 2400;
/// Valid Set-1 keyboard scan code lower bound.
const MIN_SCANCODE: u16 = 0x01;
/// Valid Set-1 keyboard scan code upper bound.
const MAX_SCANCODE: u16 = 0x7F;

const SCAN_CTRL: u16 = 0x1D;
const SCAN_ALT: u16 = 0x38;
const SCAN_DELETE: u16 = 0x53;
const SCAN_ENTER: u16 = 0x1C;
const SCAN_TAB: u16 = 0x0F;

const ALL_BUTTONS: [HidButton; 5] = [
    HidButton::Left,
    HidButton::Right,
    HidButton::Middle,
    HidButton::X1,
    HidButton::X2,
];

/// Unified remote input command dispatched to the session input loop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionInputCmd {
    Hid(HidEvent),
    Text(String),
}

/// Sanitized Win32 input token produced from remote `ControlMessage::InputText`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputTextToken {
    /// Hardware Set-1 scan-code tap (Enter `0x1C`, Tab `0x0F`).
    ScanTap { scan: u16, extended: bool },
    /// Single UTF-16 code unit emitted via `KEYEVENTF_UNICODE` (paired down + up).
    UnicodeUnit(u16),
}

/// Sanitize arbitrary UTF-8 input text into bounded Win32 input tokens:
/// - Caps output at [`MAX_INPUT_TEXT_CHARS`] (256 logical characters)
/// - Normalizes `\r\n` -> `\n`
/// - Maps `\n` / `\r` -> Enter scan code `(0x1C, false)`
/// - Maps `\t` -> Tab scan code `(0x0F, false)`
/// - Drops other C0 control characters (`< 0x20`) and DEL (`0x7F`)
/// - Encodes remaining Unicode scalar values into UTF-16 code units (including surrogate pairs).
pub fn sanitize_input_text_tokens(text: &str) -> Vec<InputTextToken> {
    let mut tokens = Vec::with_capacity(text.len().min(MAX_INPUT_TEXT_CHARS * 2));
    let mut chars = text.chars().peekable();
    let mut emitted_chars = 0usize;
    let mut scanned_chars = 0usize;
    let max_scanned = MAX_INPUT_TEXT_CHARS * 4;

    while let Some(ch) = chars.next() {
        if emitted_chars >= MAX_INPUT_TEXT_CHARS || scanned_chars >= max_scanned {
            break;
        }
        scanned_chars += 1;

        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                let _ = chars.next();
                scanned_chars += 1;
            }
            tokens.push(InputTextToken::ScanTap {
                scan: SCAN_ENTER,
                extended: false,
            });
            emitted_chars += 1;
            continue;
        }
        if ch == '\n' {
            tokens.push(InputTextToken::ScanTap {
                scan: SCAN_ENTER,
                extended: false,
            });
            emitted_chars += 1;
            continue;
        }
        if ch == '\t' {
            tokens.push(InputTextToken::ScanTap {
                scan: SCAN_TAB,
                extended: false,
            });
            emitted_chars += 1;
            continue;
        }

        let code = ch as u32;
        if code < 0x20 || code == 0x7F {
            continue;
        }

        let mut utf16 = [0u16; 2];
        for &unit in ch.encode_utf16(&mut utf16).iter() {
            tokens.push(InputTextToken::UnicodeUnit(unit));
        }
        emitted_chars += 1;
    }

    tokens
}

fn button_bit(button: HidButton) -> u8 {
    match button {
        HidButton::Left => 1 << 0,
        HidButton::Right => 1 << 1,
        HidButton::Middle => 1 << 2,
        HidButton::X1 => 1 << 3,
        HidButton::X2 => 1 << 4,
    }
}

/// Map normalized `(0..=65535, 0..=65535)` coordinates on a target `monitor` into
/// Win32 `MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK` coordinates `(0..=65535, 0..=65535)`
/// across the full `virtual_desktop` bounding rectangle (supporting negative-origin monitors).
pub fn map_normalized_to_virtual_desktop(
    x_norm: u16,
    y_norm: u16,
    monitor: MonitorRect,
    virtual_desktop: MonitorRect,
) -> (i32, i32) {
    let mon_w = monitor.width.max(1);
    let mon_h = monitor.height.max(1);
    let v_w = virtual_desktop.width.max(1);
    let v_h = virtual_desktop.height.max(1);

    let px_x = if mon_w <= 1 {
        monitor.left as f64
    } else {
        monitor.left as f64 + (x_norm as f64 / 65535.0) * ((mon_w - 1) as f64)
    };
    let px_y = if mon_h <= 1 {
        monitor.top as f64
    } else {
        monitor.top as f64 + (y_norm as f64 / 65535.0) * ((mon_h - 1) as f64)
    };

    let vx = if v_w <= 1 {
        0
    } else {
        (((px_x - virtual_desktop.left as f64) / ((v_w - 1) as f64)) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32
    };
    let vy = if v_h <= 1 {
        0
    } else {
        (((px_y - virtual_desktop.top as f64) / ((v_h - 1) as f64)) * 65535.0)
            .round()
            .clamp(0.0, 65535.0) as i32
    };

    (vx, vy)
}

/// Map normalized `(0..=65535, 0..=65535)` coordinates on a target `monitor` into
/// absolute Win32 virtual screen pixel coordinates `(x, y)` for `InjectSyntheticPointerInput`.
pub fn map_normalized_to_monitor_pixel(
    x_norm: u16,
    y_norm: u16,
    monitor: MonitorRect,
) -> (i32, i32) {
    let mon_w = monitor.width.max(1);
    let mon_h = monitor.height.max(1);
    let px_x = if mon_w <= 1 {
        monitor.left
    } else {
        monitor.left
            + ((x_norm as f64 / 65535.0) * ((mon_w - 1) as f64)).round() as i32
    };
    let px_y = if mon_h <= 1 {
        monitor.top
    } else {
        monitor.top
            + ((y_norm as f64 / 65535.0) * ((mon_h - 1) as f64)).round() as i32
    };
    (
        px_x.clamp(monitor.left, monitor.left + mon_w - 1),
        px_y.clamp(monitor.top, monitor.top + mon_h - 1),
    )
}

/// Returns `true` if virtual-screen pixel `(x, y)` falls inside `rect`.
pub fn rect_contains_point(rect: MonitorRect, x: i32, y: i32) -> bool {
    let right = rect.left.saturating_add(rect.width.max(1));
    let bottom = rect.top.saturating_add(rect.height.max(1));
    x >= rect.left && x < right && y >= rect.top && y < bottom
}

/// Stateful per-session remote input injector with stuck-key protection (`Drop::release_all`),
/// native Windows `PT_TOUCH` injection for Extended Display (isolating Screen 1's mouse pointer),
/// and Win32 safety guardrails (`Ctrl+Alt+Delete` block, scan-code validation, delta clamping).
pub struct RemoteInputState {
    held_buttons: u8,
    held_keys: Vec<(u16, bool)>,
    active_touches: [Option<(i32, i32)>; MAX_TOUCH_CONTACTS],
    saved_touch_cursor: Option<(i32, i32)>,
    touch_restore_gen: Arc<AtomicU64>,
    abs_saved_cursor: Option<(i32, i32)>,
    abs_blocked_by_clip: bool,
    inject_os: bool,
    active_monitor_rect: Arc<RwLock<Option<MonitorRect>>>,
    #[cfg(windows)]
    touch_device: Option<win32::SyntheticTouchDevice>,
}

impl Default for RemoteInputState {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteInputState {
    /// Create a live injector that dispatches Win32 `SendInput` events.
    pub fn new() -> Self {
        Self::with_monitor_rect(Arc::new(RwLock::new(None)))
    }

    /// Create a live injector bound to a shared extended-display [`MonitorRect`] so
    /// [`HidEvent::MouseMoveAbs`] targets the streamed monitor accurately.
    pub fn with_monitor_rect(active_monitor_rect: Arc<RwLock<Option<MonitorRect>>>) -> Self {
        Self {
            held_buttons: 0,
            held_keys: Vec::with_capacity(MAX_HELD_KEYS),
            active_touches: [None; MAX_TOUCH_CONTACTS],
            saved_touch_cursor: None,
            touch_restore_gen: Arc::new(AtomicU64::new(0)),
            abs_saved_cursor: None,
            abs_blocked_by_clip: false,
            inject_os: true,
            active_monitor_rect,
            #[cfg(windows)]
            touch_device: None,
        }
    }

    /// Create a dry-run injector for unit tests that tracks state & guardrails without
    /// ever injecting synthetic mouse/keyboard events into the host desktop.
    #[cfg(test)]
    pub(crate) fn new_dry_run() -> Self {
        Self {
            held_buttons: 0,
            held_keys: Vec::with_capacity(MAX_HELD_KEYS),
            active_touches: [None; MAX_TOUCH_CONTACTS],
            saved_touch_cursor: None,
            touch_restore_gen: Arc::new(AtomicU64::new(0)),
            abs_saved_cursor: None,
            abs_blocked_by_clip: false,
            inject_os: false,
            active_monitor_rect: Arc::new(RwLock::new(None)),
            #[cfg(windows)]
            touch_device: None,
        }
    }

    pub fn held_buttons_mask(&self) -> u8 {
        self.held_buttons
    }

    pub fn held_keys(&self) -> &[(u16, bool)] {
        &self.held_keys
    }

    pub fn active_touch_count(&self) -> usize {
        self.active_touches.iter().filter(|c| c.is_some()).count()
    }

    fn is_ctrl_held(&self) -> bool {
        self.held_keys
            .iter()
            .any(|&(scan, _)| scan == SCAN_CTRL)
    }

    fn is_alt_held(&self) -> bool {
        self.held_keys
            .iter()
            .any(|&(scan, _)| scan == SCAN_ALT)
    }

    fn is_delete_held(&self) -> bool {
        self.held_keys
            .iter()
            .any(|&(scan, _)| scan == SCAN_DELETE)
    }

    /// Process a single binary HID event from the phone.
    pub fn handle_event(&mut self, event: HidEvent) {
        match event {
            HidEvent::MouseMove { dx, dy } => {
                // Explicit relative mouse movement (KB+PAD / TRACKPAD) owns the cursor directly.
                self.abs_saved_cursor = None;
                self.abs_blocked_by_clip = false;
                let dx = dx.clamp(-MAX_MOUSE_DELTA, MAX_MOUSE_DELTA);
                let dy = dy.clamp(-MAX_MOUSE_DELTA, MAX_MOUSE_DELTA);
                if dx == 0 && dy == 0 {
                    return;
                }
                if self.inject_os {
                    #[cfg(windows)]
                    win32::send_mouse_move(dx, dy);
                }
            }
            HidEvent::MouseButton { button, pressed } => {
                let bit = button_bit(button);
                if pressed {
                    // If a legacy MouseMoveAbs was trapped on Screen 1 (e.g. ClipCursor),
                    // drop the click so touching the phone NEVER clicks Screen 1!
                    if self.abs_blocked_by_clip {
                        return;
                    }
                    if (self.held_buttons & bit) != 0 {
                        return;
                    }
                    self.held_buttons |= bit;
                    if self.inject_os {
                        #[cfg(windows)]
                        win32::send_mouse_button(button, true);
                    }
                } else {
                    if (self.held_buttons & bit) == 0 {
                        if self.abs_blocked_by_clip {
                            self.abs_blocked_by_clip = false;
                            self.abs_saved_cursor = None;
                        }
                        return;
                    }
                    self.held_buttons &= !bit;
                    if self.inject_os {
                        #[cfg(windows)]
                        win32::send_mouse_button(button, false);
                        if self.held_buttons == 0 {
                            if let Some((sx, sy)) = self.abs_saved_cursor.take() {
                                #[cfg(windows)]
                                win32::set_cursor_pos(sx, sy);
                                #[cfg(not(windows))]
                                let _ = (sx, sy);
                            }
                            self.abs_blocked_by_clip = false;
                        }
                    }
                }
            }
            HidEvent::MouseWheel { delta_x, delta_y } => {
                let delta_x = delta_x.clamp(-MAX_WHEEL_DELTA, MAX_WHEEL_DELTA);
                let delta_y = delta_y.clamp(-MAX_WHEEL_DELTA, MAX_WHEEL_DELTA);
                if delta_x == 0 && delta_y == 0 {
                    return;
                }
                if self.inject_os {
                    #[cfg(windows)]
                    win32::send_mouse_wheel(delta_x, delta_y);
                }
            }
            HidEvent::KeyEvent {
                scan,
                extended,
                pressed,
            } => {
                if !(MIN_SCANCODE..=MAX_SCANCODE).contains(&scan) {
                    return;
                }
                let key = (scan, extended);
                if pressed {
                    // Explicitly block Ctrl+Alt+Delete regardless of left/right modifier or numpad Del.
                    let would_have_ctrl = self.is_ctrl_held() || scan == SCAN_CTRL;
                    let would_have_alt = self.is_alt_held() || scan == SCAN_ALT;
                    let would_have_del = self.is_delete_held() || scan == SCAN_DELETE;
                    if would_have_ctrl && would_have_alt && would_have_del {
                        return;
                    }

                    if !self.held_keys.contains(&key) {
                        if self.held_keys.len() >= MAX_HELD_KEYS {
                            return;
                        }
                        self.held_keys.push(key);
                    }
                    if self.inject_os {
                        #[cfg(windows)]
                        win32::send_scancode_key(scan, extended, false);
                    }
                } else if let Some(pos) = self.held_keys.iter().position(|&k| k == key) {
                    self.held_keys.remove(pos);
                    if self.inject_os {
                        #[cfg(windows)]
                        win32::send_scancode_key(scan, extended, true);
                    }
                }
            }
            HidEvent::ReleaseAll => {
                self.release_all();
            }
            HidEvent::MouseMoveAbs { x_norm, y_norm } => {
                if self.inject_os {
                    let target_mon = *self.active_monitor_rect.read();
                    #[cfg(windows)]
                    {
                        if let Some(mon) = target_mon {
                            if self.abs_saved_cursor.is_none() && self.held_buttons == 0 {
                                if let Some((cx, cy)) = win32::get_cursor_pos() {
                                    if !rect_contains_point(mon, cx, cy) {
                                        self.abs_saved_cursor = Some((cx, cy));
                                    }
                                }
                            }
                            win32::send_mouse_move_abs(x_norm, y_norm, Some(mon));
                            // Verify the pointer actually moved onto the extended monitor
                            // (not trapped on Screen 1 by ClipCursor / fullscreen lock).
                            self.abs_blocked_by_clip = win32::get_cursor_pos()
                                .map(|(cx, cy)| !rect_contains_point(mon, cx, cy))
                                .unwrap_or(false);
                        } else {
                            win32::send_mouse_move_abs(x_norm, y_norm, None);
                            self.abs_blocked_by_clip = false;
                        }
                    }
                    #[cfg(not(windows))]
                    let _ = (x_norm, y_norm, target_mon);
                }
            }
            HidEvent::TouchContact {
                contact_id,
                phase,
                x_norm,
                y_norm,
            } => {
                self.handle_touch_contact(contact_id, phase, x_norm, y_norm);
            }
        }
    }

    fn handle_touch_contact(
        &mut self,
        contact_id: u8,
        phase: TouchPhase,
        x_norm: u16,
        y_norm: u16,
    ) {
        let slot = contact_id as usize;
        if slot >= MAX_TOUCH_CONTACTS {
            return;
        }
        let target_mon = *self.active_monitor_rect.read();
        let mon = target_mon.unwrap_or_else(|| {
            #[cfg(windows)]
            {
                win32::primary_monitor_rect()
            }
            #[cfg(not(windows))]
            {
                MonitorRect {
                    left: 0,
                    top: 0,
                    width: 1920,
                    height: 1080,
                }
            }
        });
        let (px_x, px_y) = map_normalized_to_monitor_pixel(x_norm, y_norm, mon);
        let had_active = self.active_touch_count() > 0;

        match phase {
            TouchPhase::Down => {
                // Invalidate any pending post-lift cursor restoration when a new touch starts.
                self.touch_restore_gen.fetch_add(1, Ordering::AcqRel);
                if !had_active && self.inject_os {
                    #[cfg(windows)]
                    if let Some((cx, cy)) = win32::get_cursor_pos() {
                        if !rect_contains_point(mon, cx, cy) {
                            self.saved_touch_cursor = Some((cx, cy));
                        } else {
                            self.saved_touch_cursor = None;
                        }
                    }
                }
                let was_down = self.active_touches[slot].is_some();
                self.active_touches[slot] = Some((px_x, px_y));
                if self.inject_os {
                    #[cfg(windows)]
                    self.inject_touch_frame_win32(
                        slot,
                        if was_down {
                            TouchPhase::Move
                        } else {
                            TouchPhase::Down
                        },
                    );
                }
            }
            TouchPhase::Move => {
                if self.active_touches[slot].is_none() {
                    return;
                }
                self.active_touches[slot] = Some((px_x, px_y));
                if self.inject_os {
                    #[cfg(windows)]
                    self.inject_touch_frame_win32(slot, TouchPhase::Move);
                }
            }
            TouchPhase::Up | TouchPhase::Cancel => {
                if self.active_touches[slot].is_none() {
                    return;
                }
                self.active_touches[slot] = Some((px_x, px_y));
                if self.inject_os {
                    #[cfg(windows)]
                    self.inject_touch_frame_win32(slot, phase);
                }
                self.active_touches[slot] = None;
                if self.active_touch_count() == 0 {
                    if let Some((sx, sy)) = self.saved_touch_cursor.take() {
                        if self.inject_os {
                            #[cfg(windows)]
                            {
                                let gen = self.touch_restore_gen.fetch_add(1, Ordering::AcqRel) + 1;
                                win32::schedule_cursor_restore_if_pulled(
                                    sx,
                                    sy,
                                    mon,
                                    Arc::clone(&self.touch_restore_gen),
                                    gen,
                                );
                            }
                            #[cfg(not(windows))]
                            let _ = (sx, sy);
                        }
                    }
                }
            }
        }
    }

    #[cfg(windows)]
    fn inject_touch_frame_win32(&mut self, changed_slot: usize, changed_phase: TouchPhase) {
        if self.touch_device.is_none() {
            self.touch_device = win32::SyntheticTouchDevice::new(MAX_TOUCH_CONTACTS as u32);
        }
        let Some(dev) = self.touch_device.as_ref() else {
            return;
        };
        if !dev.inject_frame(&self.active_touches, changed_slot, changed_phase) {
            // Windows cancels synthetic touch contacts on WM_DISPLAYCHANGE / resolution switch.
            // Recreate the synthetic touch device cleanly so the next tap succeeds immediately.
            self.touch_device = win32::SyntheticTouchDevice::new(MAX_TOUCH_CONTACTS as u32);
            self.active_touches = [None; MAX_TOUCH_CONTACTS];
            self.saved_touch_cursor = None;
        }
    }

    /// Sanitize and inject UTF-8 text via a single batched Win32 `SendInput` call.
    pub fn handle_text(&mut self, text: &str) {
        let tokens = sanitize_input_text_tokens(text);
        if tokens.is_empty() || !self.inject_os {
            return;
        }
        #[cfg(windows)]
        win32::send_input_text_tokens(&tokens);
        #[cfg(not(windows))]
        let _ = tokens;
    }

    /// Release every currently held synthetic keyboard key, mouse button, and touch contact.
    pub fn release_all(&mut self) {
        let has_touches = self.active_touch_count() > 0;
        if self.held_keys.is_empty() && self.held_buttons == 0 && !has_touches {
            self.abs_saved_cursor = None;
            self.abs_blocked_by_clip = false;
            return;
        }
        let keys_to_release: Vec<(u16, bool)> = self.held_keys.drain(..).rev().collect();
        let buttons_mask = self.held_buttons;
        self.held_buttons = 0;
        self.abs_saved_cursor = None;
        self.abs_blocked_by_clip = false;

        if has_touches {
            let touches_snapshot = self.active_touches;
            self.active_touches = [None; MAX_TOUCH_CONTACTS];
            self.saved_touch_cursor = None;
            if self.inject_os {
                #[cfg(windows)]
                if let Some(dev) = self.touch_device.as_ref() {
                    dev.cancel_all(&touches_snapshot);
                }
                #[cfg(not(windows))]
                let _ = touches_snapshot;
            }
        }

        if self.inject_os && (!keys_to_release.is_empty() || buttons_mask != 0) {
            #[cfg(windows)]
            win32::send_release_batch(&keys_to_release, buttons_mask);
            #[cfg(not(windows))]
            let _ = (keys_to_release, buttons_mask);
        }
    }
}

impl Drop for RemoteInputState {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(windows)]
mod win32 {
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use super::{
        button_bit, map_normalized_to_virtual_desktop, rect_contains_point, InputTextToken,
        ALL_BUTTONS, MAX_TOUCH_CONTACTS,
    };
    use crate::display::MonitorRect;
    use nectada_proto::{HidButton, TouchPhase};
    use tracing::warn;
    use windows::Win32::Foundation::{POINT, RECT};
    use windows::Win32::UI::Controls::{
        CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
        POINTER_FEEDBACK_INDIRECT, POINTER_FEEDBACK_NONE, POINTER_TYPE_INFO, POINTER_TYPE_INFO_0,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
        KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE,
        MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
        MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
        MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, MOUSEINPUT,
        VIRTUAL_KEY,
    };
    use windows::Win32::UI::Input::Pointer::{
        InjectSyntheticPointerInput, POINTER_FLAGS, POINTER_FLAG_CANCELED, POINTER_FLAG_DOWN,
        POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
        POINTER_INFO, POINTER_TOUCH_INFO,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SetCursorPos, PT_TOUCH, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
        SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        TOUCH_MASK_CONTACTAREA, TOUCH_MASK_ORIENTATION, TOUCH_MASK_PRESSURE,
    };

    pub struct SyntheticTouchDevice {
        raw_handle: usize,
    }

    impl SyntheticTouchDevice {
        pub fn new(max_contacts: u32) -> Option<Self> {
            unsafe {
                let handle =
                    CreateSyntheticPointerDevice(PT_TOUCH, max_contacts, POINTER_FEEDBACK_NONE)
                        .or_else(|_| {
                            CreateSyntheticPointerDevice(
                                PT_TOUCH,
                                max_contacts,
                                POINTER_FEEDBACK_INDIRECT,
                            )
                        });
                match handle {
                    Ok(h) if !h.is_invalid() => Some(Self {
                        raw_handle: h.0 as usize,
                    }),
                    Ok(_) => None,
                    Err(err) => {
                        warn!("CreateSyntheticPointerDevice(PT_TOUCH) unavailable: {err:#}");
                        None
                    }
                }
            }
        }

        fn build_touch_info(contact_id: u32, x: i32, y: i32, flags: POINTER_FLAGS) -> POINTER_TYPE_INFO {
            let mut touch = POINTER_TOUCH_INFO::default();
            touch.pointerInfo = POINTER_INFO {
                pointerType: PT_TOUCH,
                pointerId: contact_id,
                pointerFlags: flags,
                ptPixelLocation: POINT { x, y },
                ..Default::default()
            };
            touch.touchMask = TOUCH_MASK_CONTACTAREA | TOUCH_MASK_ORIENTATION | TOUCH_MASK_PRESSURE;
            touch.rcContact = RECT {
                left: x.saturating_sub(2),
                top: y.saturating_sub(2),
                right: x.saturating_add(2),
                bottom: y.saturating_add(2),
            };
            touch.orientation = 90;
            touch.pressure = 512;
            POINTER_TYPE_INFO {
                r#type: PT_TOUCH,
                Anonymous: POINTER_TYPE_INFO_0 { touchInfo: touch },
            }
        }

        pub fn inject_frame(
            &self,
            active_touches: &[Option<(i32, i32)>; MAX_TOUCH_CONTACTS],
            changed_slot: usize,
            changed_phase: TouchPhase,
        ) -> bool {
            let mut batch: Vec<POINTER_TYPE_INFO> = Vec::with_capacity(MAX_TOUCH_CONTACTS);
            for (slot, maybe_pos) in active_touches.iter().enumerate() {
                let Some((x, y)) = *maybe_pos else {
                    continue;
                };
                let flags = if slot == changed_slot {
                    match changed_phase {
                        TouchPhase::Down => {
                            POINTER_FLAG_DOWN | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                        }
                        TouchPhase::Move => {
                            POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                        }
                        TouchPhase::Up => POINTER_FLAG_UP,
                        TouchPhase::Cancel => POINTER_FLAG_UP | POINTER_FLAG_CANCELED,
                    }
                } else {
                    POINTER_FLAG_UPDATE | POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT
                };
                batch.push(Self::build_touch_info(slot as u32, x, y, flags));
            }
            if batch.is_empty() {
                return true;
            }
            let dev = HSYNTHETICPOINTERDEVICE(self.raw_handle as *mut c_void);
            unsafe { InjectSyntheticPointerInput(dev, &batch).is_ok() }
        }

        pub fn cancel_all(&self, active_touches: &[Option<(i32, i32)>; MAX_TOUCH_CONTACTS]) {
            let mut batch: Vec<POINTER_TYPE_INFO> = Vec::with_capacity(MAX_TOUCH_CONTACTS);
            for (slot, maybe_pos) in active_touches.iter().enumerate() {
                let Some((x, y)) = *maybe_pos else {
                    continue;
                };
                batch.push(Self::build_touch_info(
                    slot as u32,
                    x,
                    y,
                    POINTER_FLAG_UP | POINTER_FLAG_CANCELED,
                ));
            }
            if batch.is_empty() {
                return;
            }
            let dev = HSYNTHETICPOINTERDEVICE(self.raw_handle as *mut c_void);
            unsafe {
                let _ = InjectSyntheticPointerInput(dev, &batch);
            }
        }
    }

    impl Drop for SyntheticTouchDevice {
        fn drop(&mut self) {
            if self.raw_handle != 0 {
                let dev = HSYNTHETICPOINTERDEVICE(self.raw_handle as *mut c_void);
                unsafe {
                    DestroySyntheticPointerDevice(dev);
                }
                self.raw_handle = 0;
            }
        }
    }

    pub fn primary_monitor_rect() -> MonitorRect {
        unsafe {
            MonitorRect {
                left: 0,
                top: 0,
                width: GetSystemMetrics(SM_CXSCREEN).max(1),
                height: GetSystemMetrics(SM_CYSCREEN).max(1),
            }
        }
    }

    pub fn get_cursor_pos() -> Option<(i32, i32)> {
        let mut pt = POINT::default();
        unsafe { GetCursorPos(&mut pt).ok().map(|()| (pt.x, pt.y)) }
    }

    pub fn set_cursor_pos(x: i32, y: i32) {
        unsafe {
            let _ = SetCursorPos(x, y);
        }
    }

    /// Windows asynchronously promotes `PT_TOUCH` lift into legacy `WM_LBUTTONUP` (~10–35 ms),
    /// which can pull the system mouse pointer onto the touched secondary monitor.
    /// Wait briefly without blocking input, then silently restore the mouse pointer back to
    /// Screen 1 ONLY if it is currently sitting inside `touched_monitor` and no new touch started.
    pub fn schedule_cursor_restore_if_pulled(
        saved_x: i32,
        saved_y: i32,
        touched_monitor: MonitorRect,
        gen_counter: Arc<AtomicU64>,
        expected_gen: u64,
    ) {
        let _ = std::thread::Builder::new()
            .name("nectada-cursor-restore".to_string())
            .spawn(move || {
                for wait_ms in [15u64, 35u64] {
                    std::thread::sleep(Duration::from_millis(wait_ms));
                    if gen_counter.load(Ordering::Acquire) != expected_gen {
                        return;
                    }
                    if let Some((cx, cy)) = get_cursor_pos() {
                        if rect_contains_point(touched_monitor, cx, cy) {
                            set_cursor_pos(saved_x, saved_y);
                        }
                    }
                }
            });
    }

    const XBUTTON1_DATA: u32 = 1;
    const XBUTTON2_DATA: u32 = 2;

    fn make_mouse_input(
        dx: i32,
        dy: i32,
        mouse_data: u32,
        flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS,
    ) -> INPUT {
        INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: mouse_data,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn make_mouse_button_input(button: HidButton, pressed: bool) -> INPUT {
        let (flags, data) = match (button, pressed) {
            (HidButton::Left, true) => (MOUSEEVENTF_LEFTDOWN, 0),
            (HidButton::Left, false) => (MOUSEEVENTF_LEFTUP, 0),
            (HidButton::Right, true) => (MOUSEEVENTF_RIGHTDOWN, 0),
            (HidButton::Right, false) => (MOUSEEVENTF_RIGHTUP, 0),
            (HidButton::Middle, true) => (MOUSEEVENTF_MIDDLEDOWN, 0),
            (HidButton::Middle, false) => (MOUSEEVENTF_MIDDLEUP, 0),
            (HidButton::X1, true) => (MOUSEEVENTF_XDOWN, XBUTTON1_DATA),
            (HidButton::X1, false) => (MOUSEEVENTF_XUP, XBUTTON1_DATA),
            (HidButton::X2, true) => (MOUSEEVENTF_XDOWN, XBUTTON2_DATA),
            (HidButton::X2, false) => (MOUSEEVENTF_XUP, XBUTTON2_DATA),
        };
        make_mouse_input(0, 0, data, flags)
    }

    fn make_scancode_input(scan: u16, extended: bool, key_up: bool) -> INPUT {
        let mut flags = KEYEVENTF_SCANCODE;
        if extended {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if key_up {
            flags |= KEYEVENTF_KEYUP;
        }
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn make_unicode_input(utf16_unit: u16, key_up: bool) -> INPUT {
        let flags = if key_up {
            KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
        } else {
            KEYEVENTF_UNICODE
        };
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(0),
                    wScan: utf16_unit,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    fn dispatch_inputs(inputs: &[INPUT]) {
        if inputs.is_empty() {
            return;
        }
        unsafe {
            let _ = SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
        }
    }

    pub fn send_mouse_move(dx: i16, dy: i16) {
        let input = make_mouse_input(dx as i32, dy as i32, 0, MOUSEEVENTF_MOVE);
        dispatch_inputs(&[input]);
    }

    pub fn send_mouse_move_abs(x_norm: u16, y_norm: u16, active_monitor: Option<MonitorRect>) {
        let vdesk = unsafe {
            MonitorRect {
                left: GetSystemMetrics(SM_XVIRTUALSCREEN),
                top: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1),
            }
        };
        let mon = active_monitor.unwrap_or_else(|| unsafe {
            MonitorRect {
                left: 0,
                top: 0,
                width: GetSystemMetrics(SM_CXSCREEN).max(1),
                height: GetSystemMetrics(SM_CYSCREEN).max(1),
            }
        });
        let (abs_x, abs_y) = map_normalized_to_virtual_desktop(x_norm, y_norm, mon, vdesk);
        let input = make_mouse_input(
            abs_x,
            abs_y,
            0,
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        );
        dispatch_inputs(&[input]);
    }

    pub fn send_mouse_button(button: HidButton, pressed: bool) {
        let input = make_mouse_button_input(button, pressed);
        dispatch_inputs(&[input]);
    }

    pub fn send_mouse_wheel(delta_x: i16, delta_y: i16) {
        let mut inputs = Vec::with_capacity(2);
        if delta_y != 0 {
            inputs.push(make_mouse_input(
                0,
                0,
                delta_y as i32 as u32,
                MOUSEEVENTF_WHEEL,
            ));
        }
        if delta_x != 0 {
            inputs.push(make_mouse_input(
                0,
                0,
                delta_x as i32 as u32,
                MOUSEEVENTF_HWHEEL,
            ));
        }
        dispatch_inputs(&inputs);
    }

    pub fn send_scancode_key(scan: u16, extended: bool, key_up: bool) {
        let input = make_scancode_input(scan, extended, key_up);
        dispatch_inputs(&[input]);
    }

    pub fn send_input_text_tokens(tokens: &[InputTextToken]) {
        let mut inputs = Vec::with_capacity(tokens.len() * 2);
        for &tok in tokens {
            match tok {
                InputTextToken::ScanTap { scan, extended } => {
                    inputs.push(make_scancode_input(scan, extended, false));
                    inputs.push(make_scancode_input(scan, extended, true));
                }
                InputTextToken::UnicodeUnit(unit) => {
                    inputs.push(make_unicode_input(unit, false));
                    inputs.push(make_unicode_input(unit, true));
                }
            }
        }
        dispatch_inputs(&inputs);
    }

    pub fn send_release_batch(keys_to_release: &[(u16, bool)], buttons_mask: u8) {
        let mut inputs = Vec::with_capacity(keys_to_release.len() + ALL_BUTTONS.len());
        for &(scan, extended) in keys_to_release {
            inputs.push(make_scancode_input(scan, extended, true));
        }
        for button in ALL_BUTTONS {
            if (buttons_mask & button_bit(button)) != 0 {
                inputs.push(make_mouse_button_input(button, false));
            }
        }
        dispatch_inputs(&inputs);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_input_text_handles_newlines_tabs_control_chars_emoji_and_cap() {
        // \r\n normalized to a single Enter, \r alone -> Enter, \t -> Tab, C0 & DEL dropped
        let tokens = sanitize_input_text_tokens("a\r\nb\rc\td\x00\x07\x1B\x7Fe");
        assert_eq!(
            tokens,
            vec![
                InputTextToken::UnicodeUnit('a' as u16),
                InputTextToken::ScanTap {
                    scan: SCAN_ENTER,
                    extended: false,
                },
                InputTextToken::UnicodeUnit('b' as u16),
                InputTextToken::ScanTap {
                    scan: SCAN_ENTER,
                    extended: false,
                },
                InputTextToken::UnicodeUnit('c' as u16),
                InputTextToken::ScanTap {
                    scan: SCAN_TAB,
                    extended: false,
                },
                InputTextToken::UnicodeUnit('d' as u16),
                InputTextToken::UnicodeUnit('e' as u16),
            ]
        );

        // Non-BMP emoji produces UTF-16 surrogate pair (2 code units)
        let emoji_tokens = sanitize_input_text_tokens("🚀");
        let expected_units: Vec<InputTextToken> = "🚀"
            .encode_utf16()
            .map(InputTextToken::UnicodeUnit)
            .collect();
        assert_eq!(expected_units.len(), 2);
        assert_eq!(emoji_tokens, expected_units);

        // Caps at MAX_INPUT_TEXT_CHARS (256 chars)
        let long_text = "x".repeat(MAX_INPUT_TEXT_CHARS + 50);
        let capped = sanitize_input_text_tokens(&long_text);
        assert_eq!(capped.len(), MAX_INPUT_TEXT_CHARS);
    }

    #[test]
    fn remote_input_state_blocks_ctrl_alt_delete_variants() {
        // Left Ctrl + Left Alt + Extended Delete -> blocked
        let mut state = RemoteInputState::new_dry_run();
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_CTRL,
            extended: false,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_ALT,
            extended: false,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_DELETE,
            extended: true,
            pressed: true,
        });
        assert!(!state.held_keys().contains(&(SCAN_DELETE, true)));
        assert_eq!(state.held_keys().len(), 2);

        // Right Ctrl + Right Alt + Numpad (non-extended) Delete -> blocked
        state.release_all();
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_CTRL,
            extended: true,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_ALT,
            extended: true,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_DELETE,
            extended: false,
            pressed: true,
        });
        assert!(!state.held_keys().contains(&(SCAN_DELETE, false)));

        // Standalone Delete without Ctrl+Alt is allowed
        state.release_all();
        state.handle_event(HidEvent::KeyEvent {
            scan: SCAN_DELETE,
            extended: true,
            pressed: true,
        });
        assert_eq!(state.held_keys(), &[(SCAN_DELETE, true)]);
    }

    #[test]
    fn remote_input_state_validates_scancodes_caps_held_keys_and_releases_all() {
        let mut state = RemoteInputState::new_dry_run();

        // Reject out-of-range scancodes (0 and > 0x7F)
        state.handle_event(HidEvent::KeyEvent {
            scan: 0,
            extended: false,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: 0x80,
            extended: false,
            pressed: true,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: 0xFFFF,
            extended: true,
            pressed: true,
        });
        assert!(state.held_keys().is_empty());

        // Cap simultaneously held keys at MAX_HELD_KEYS (16), deduplicating repeats
        for scan in 0x01u16..=0x18 {
            state.handle_event(HidEvent::KeyEvent {
                scan,
                extended: false,
                pressed: true,
            });
        }
        assert_eq!(state.held_keys().len(), MAX_HELD_KEYS);
        // Repeat of already-held key does not grow vec
        state.handle_event(HidEvent::KeyEvent {
            scan: 0x01,
            extended: false,
            pressed: true,
        });
        assert_eq!(state.held_keys().len(), MAX_HELD_KEYS);

        // Mouse buttons tracked in bitmask
        state.handle_event(HidEvent::MouseButton {
            button: HidButton::Left,
            pressed: true,
        });
        state.handle_event(HidEvent::MouseButton {
            button: HidButton::X2,
            pressed: true,
        });
        assert_eq!(
            state.held_buttons_mask(),
            button_bit(HidButton::Left) | button_bit(HidButton::X2)
        );

        // Release single mouse button and single key
        state.handle_event(HidEvent::MouseButton {
            button: HidButton::Left,
            pressed: false,
        });
        state.handle_event(HidEvent::KeyEvent {
            scan: 0x01,
            extended: false,
            pressed: false,
        });
        assert_eq!(state.held_buttons_mask(), button_bit(HidButton::X2));
        assert_eq!(state.held_keys().len(), MAX_HELD_KEYS - 1);

        // ReleaseAll clears all held keys and buttons
        state.handle_event(HidEvent::ReleaseAll);
        assert!(state.held_keys().is_empty());
        assert_eq!(state.held_buttons_mask(), 0);

        // MouseMove / MouseWheel / handle_text are safe no-ops in dry-run mode
        state.handle_event(HidEvent::MouseMove {
            dx: i16::MIN,
            dy: i16::MAX,
        });
        state.handle_event(HidEvent::MouseWheel {
            delta_x: -5000,
            delta_y: 5000,
        });
        state.handle_event(HidEvent::MouseMoveAbs {
            x_norm: 32768,
            y_norm: 16384,
        });
        state.handle_text("hello world\n");
    }

    #[test]
    fn map_normalized_to_virtual_desktop_handles_single_right_left_and_clamping() {
        // 1. Single primary monitor (0, 0, 1920, 1080) -> identity mapping
        let primary = MonitorRect {
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        };
        assert_eq!(map_normalized_to_virtual_desktop(0, 0, primary, primary), (0, 0));
        assert_eq!(
            map_normalized_to_virtual_desktop(65535, 65535, primary, primary),
            (65535, 65535)
        );
        assert_eq!(
            map_normalized_to_virtual_desktop(32768, 32768, primary, primary),
            (32768, 32768)
        );

        // 2. Right-of-primary extended monitor (1920, 0, 1920, 1080) in 3840x1080 virtual desktop
        let right_mon = MonitorRect {
            left: 1920,
            top: 0,
            width: 1920,
            height: 1080,
        };
        let vdesk_right = MonitorRect {
            left: 0,
            top: 0,
            width: 3840,
            height: 1080,
        };
        let (rx0, ry0) = map_normalized_to_virtual_desktop(0, 0, right_mon, vdesk_right);
        assert!((rx0 - 32776).abs() <= 2, "expected ~32776, got {rx0}");
        assert_eq!(ry0, 0);
        assert_eq!(
            map_normalized_to_virtual_desktop(65535, 65535, right_mon, vdesk_right),
            (65535, 65535)
        );
        let (rx_mid, ry_mid) =
            map_normalized_to_virtual_desktop(32768, 32768, right_mon, vdesk_right);
        assert!((rx_mid - 49156).abs() <= 2, "expected ~49156, got {rx_mid}");
        assert_eq!(ry_mid, 32768);

        // 3. Negative-origin left-of-primary monitor (-1920, 0, 1920, 1080)
        let left_mon = MonitorRect {
            left: -1920,
            top: 0,
            width: 1920,
            height: 1080,
        };
        let vdesk_left = MonitorRect {
            left: -1920,
            top: 0,
            width: 3840,
            height: 1080,
        };
        assert_eq!(
            map_normalized_to_virtual_desktop(0, 0, left_mon, vdesk_left),
            (0, 0)
        );
        let (lx_max, ly_max) =
            map_normalized_to_virtual_desktop(65535, 65535, left_mon, vdesk_left);
        assert!((lx_max - 32759).abs() <= 2, "expected ~32759, got {lx_max}");
        assert_eq!(ly_max, 65535);

        // 4. Out-of-bounds monitor rect clamps cleanly within [0..=65535]
        let oob_mon = MonitorRect {
            left: 5000,
            top: -500,
            width: 1920,
            height: 1080,
        };
        let (cx, cy) = map_normalized_to_virtual_desktop(65535, 0, oob_mon, primary);
        assert_eq!((cx, cy), (65535, 0));
    }

    #[test]
    fn map_normalized_to_monitor_pixel_and_rect_containment() {
        let right_mon = MonitorRect {
            left: 1920,
            top: 0,
            width: 2160,
            height: 1080,
        };
        assert_eq!(map_normalized_to_monitor_pixel(0, 0, right_mon), (1920, 0));
        assert_eq!(
            map_normalized_to_monitor_pixel(65535, 65535, right_mon),
            (1920 + 2159, 1079)
        );
        assert!(!rect_contains_point(right_mon, 500, 500));
        assert!(rect_contains_point(right_mon, 1920, 0));
        assert!(rect_contains_point(right_mon, 4079, 1079));
        assert!(!rect_contains_point(right_mon, 4080, 500));

        // Negative-origin monitor on the left
        let left_mon = MonitorRect {
            left: -1920,
            top: -100,
            width: 1920,
            height: 1080,
        };
        assert_eq!(map_normalized_to_monitor_pixel(0, 0, left_mon), (-1920, -100));
        assert_eq!(map_normalized_to_monitor_pixel(65535, 65535, left_mon), (-1, 979));
        assert!(rect_contains_point(left_mon, -1000, 200));
        assert!(!rect_contains_point(left_mon, 0, 200));
    }

    #[test]
    fn remote_input_state_tracks_multitouch_contacts_and_cancels_on_release_all() {
        let mut state = RemoteInputState::new_dry_run();
        assert_eq!(state.active_touch_count(), 0);

        // Out-of-bounds contact_id (>= MAX_TOUCH_CONTACTS) is ignored safely
        state.handle_event(HidEvent::TouchContact {
            contact_id: MAX_TOUCH_CONTACTS as u8,
            phase: TouchPhase::Down,
            x_norm: 1000,
            y_norm: 1000,
        });
        assert_eq!(state.active_touch_count(), 0);

        // Two simultaneous touches down + move
        state.handle_event(HidEvent::TouchContact {
            contact_id: 0,
            phase: TouchPhase::Down,
            x_norm: 10_000,
            y_norm: 20_000,
        });
        state.handle_event(HidEvent::TouchContact {
            contact_id: 1,
            phase: TouchPhase::Down,
            x_norm: 40_000,
            y_norm: 50_000,
        });
        assert_eq!(state.active_touch_count(), 2);

        state.handle_event(HidEvent::TouchContact {
            contact_id: 0,
            phase: TouchPhase::Move,
            x_norm: 15_000,
            y_norm: 25_000,
        });
        assert_eq!(state.active_touch_count(), 2);

        // Release finger 1 -> 1 remaining
        state.handle_event(HidEvent::TouchContact {
            contact_id: 1,
            phase: TouchPhase::Up,
            x_norm: 40_000,
            y_norm: 50_000,
        });
        assert_eq!(state.active_touch_count(), 1);

        // ReleaseAll cleanly cancels remaining active touch
        state.handle_event(HidEvent::ReleaseAll);
        assert_eq!(state.active_touch_count(), 0);
    }
}
