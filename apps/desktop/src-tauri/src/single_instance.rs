#[cfg(windows)]
mod win_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, WAIT_OBJECT_0,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, OpenEventW, SetEvent, WaitForSingleObject,
        EVENT_MODIFY_STATE, INFINITE,
    };

    pub const DEFAULT_MUTEX_NAME: &str = r"Local\NectAda.Desktop.SingleInstance";
    pub const DEFAULT_EVENT_NAME: &str = r"Local\NectAda.Desktop.ShowWindow";

    fn to_wide_null(value: &str) -> Vec<u16> {
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    #[derive(Clone)]
    pub struct ShowNotifier {
        event_raw: isize,
        shutdown: Arc<AtomicBool>,
    }

    impl ShowNotifier {
        /// Starts waiting for secondary launches on a dedicated low-overhead thread.
        /// Calling `on_show` occurs whenever another instance signals `DEFAULT_EVENT_NAME`.
        pub fn start_listener<F>(&self, on_show: F) -> Option<JoinHandle<()>>
        where
            F: Fn() + Send + 'static,
        {
            if self.event_raw == 0 {
                return None;
            }
            let event_raw = self.event_raw;
            let shutdown = Arc::clone(&self.shutdown);
            std::thread::Builder::new()
                .name("nectada-single-instance".into())
                .spawn(move || {
                    let handle = HANDLE(event_raw as *mut core::ffi::c_void);
                    loop {
                        let wait = unsafe { WaitForSingleObject(handle, INFINITE) };
                        if shutdown.load(Ordering::Acquire) || wait != WAIT_OBJECT_0 {
                            break;
                        }
                        on_show();
                    }
                })
                .ok()
        }
    }

    pub struct SingleInstanceGuard {
        mutex_handle: isize,
        event_handle: isize,
        shutdown: Arc<AtomicBool>,
        listener: Option<JoinHandle<()>>,
    }

    impl SingleInstanceGuard {
        pub fn notifier(&self) -> ShowNotifier {
            ShowNotifier {
                event_raw: self.event_handle,
                shutdown: Arc::clone(&self.shutdown),
            }
        }

        pub fn attach_listener(&mut self, handle: Option<JoinHandle<()>>) {
            self.listener = handle;
        }
    }

    impl Drop for SingleInstanceGuard {
        fn drop(&mut self) {
            self.shutdown.store(true, Ordering::Release);
            if self.event_handle != 0 {
                let ev = HANDLE(self.event_handle as *mut core::ffi::c_void);
                unsafe {
                    let _ = SetEvent(ev);
                }
            }
            if let Some(join) = self.listener.take() {
                let _ = join.join();
            }
            if self.event_handle != 0 {
                let ev = HANDLE(self.event_handle as *mut core::ffi::c_void);
                unsafe {
                    let _ = CloseHandle(ev);
                }
                self.event_handle = 0;
            }
            if self.mutex_handle != 0 {
                let mx = HANDLE(self.mutex_handle as *mut core::ffi::c_void);
                unsafe {
                    let _ = CloseHandle(mx);
                }
                self.mutex_handle = 0;
            }
        }
    }

    pub fn acquire_named(
        mutex_name: &str,
        event_name: &str,
        notify_existing: bool,
    ) -> Option<SingleInstanceGuard> {
        let mutex_w = to_wide_null(mutex_name);
        let mutex = unsafe { CreateMutexW(None, false, PCWSTR(mutex_w.as_ptr())) };
        let Ok(mutex_handle) = mutex else {
            // Fail open so an unexpected Win32 error never permanently locks the user out.
            return Some(SingleInstanceGuard {
                mutex_handle: 0,
                event_handle: 0,
                shutdown: Arc::new(AtomicBool::new(false)),
                listener: None,
            });
        };

        let already_exists = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        if already_exists {
            unsafe {
                let _ = CloseHandle(mutex_handle);
            }
            if notify_existing {
                let event_w = to_wide_null(event_name);
                if let Ok(ev) =
                    unsafe { OpenEventW(EVENT_MODIFY_STATE, false, PCWSTR(event_w.as_ptr())) }
                {
                    unsafe {
                        let _ = SetEvent(ev);
                        let _ = CloseHandle(ev);
                    }
                }
            }
            return None;
        }

        let event_w = to_wide_null(event_name);
        let event_handle = unsafe { CreateEventW(None, false, false, PCWSTR(event_w.as_ptr())) }
            .map(|h| h.0 as isize)
            .unwrap_or(0);

        Some(SingleInstanceGuard {
            mutex_handle: mutex_handle.0 as isize,
            event_handle,
            shutdown: Arc::new(AtomicBool::new(false)),
            listener: None,
        })
    }

    pub fn acquire_or_notify(notify_existing: bool) -> Option<SingleInstanceGuard> {
        acquire_named(DEFAULT_MUTEX_NAME, DEFAULT_EVENT_NAME, notify_existing)
    }
}

#[cfg(windows)]
pub use win_impl::acquire_or_notify;

#[cfg(not(windows))]
pub struct ShowNotifier;

#[cfg(not(windows))]
impl ShowNotifier {
    pub fn start_listener<F>(&self, _on_show: F) -> Option<std::thread::JoinHandle<()>>
    where
        F: Fn() + Send + 'static,
    {
        None
    }
}

#[cfg(not(windows))]
pub struct SingleInstanceGuard;

#[cfg(not(windows))]
impl SingleInstanceGuard {
    pub fn notifier(&self) -> ShowNotifier {
        ShowNotifier
    }

    pub fn attach_listener(&mut self, _handle: Option<std::thread::JoinHandle<()>>) {}
}

#[cfg(not(windows))]
pub fn acquire_or_notify(_notify_existing: bool) -> Option<SingleInstanceGuard> {
    Some(SingleInstanceGuard)
}

#[cfg(all(test, windows))]
mod tests {
    use super::win_impl::acquire_named;
    use std::sync::mpsc;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    #[test]
    fn second_instance_is_rejected_and_signals_primary() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let pid = std::process::id();
        let mutex_name = format!(r"Local\NectAda.Test.Mutex.{pid}.{nonce}");
        let event_name = format!(r"Local\NectAda.Test.Event.{pid}.{nonce}");

        let mut primary =
            acquire_named(&mutex_name, &event_name, true).expect("primary acquire should succeed");
        let (tx, rx) = mpsc::channel();
        let listener = primary.notifier().start_listener(move || {
            let _ = tx.send(());
        });
        primary.attach_listener(listener);

        assert!(
            acquire_named(&mutex_name, &event_name, true).is_none(),
            "secondary launch must be rejected while primary holds mutex"
        );
        rx.recv_timeout(Duration::from_secs(2))
            .expect("secondary launch must signal primary show event");

        drop(primary);

        let reacquired = acquire_named(&mutex_name, &event_name, false);
        assert!(
            reacquired.is_some(),
            "after primary exits, a new instance must acquire the lock"
        );
    }
}
