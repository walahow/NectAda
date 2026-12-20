//! Host-side Windows 11 `MFCreateVirtualCamera` session controller kept decoupled
//! from `crates/nectada-vcam` so `nectada-desktop` never links `DllMain`.
//!
//! Runs on a dedicated MTA background thread so it never collides with Tauri/WebView2's
//! STA (`OleInitialize`) apartment on the main UI thread.

use std::sync::mpsc;
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use windows::core::PCWSTR;
use windows::Win32::Media::MediaFoundation::{
    MFCreateVirtualCamera, MFShutdown, MFStartup, MFVirtualCameraAccess_CurrentUser,
    MFVirtualCameraLifetime_Session, MFVirtualCameraType_SoftwareCameraSource, MFSTARTUP_NOSOCKET,
    MF_VERSION,
};
use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

use super::shm::VCAM_CLSID_STR;

pub const VCAM_FRIENDLY_NAME: &str = "NectAda Camera";

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Live session handle owning the dedicated `nectada-vcam-host` thread that holds
/// the `IMFVirtualCamera` instance for `NectAda Camera`.
pub struct VirtualCameraHost {
    stop_tx: Option<mpsc::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl VirtualCameraHost {
    /// Register and start a `CurrentUser` session virtual camera backed by `VCAM_CLSID_STR`
    /// on a dedicated MTA thread.
    pub fn start() -> Result<Self> {
        let _ = super::shm::ensure_vcam_state_file();
        let (ready_tx, ready_rx) = mpsc::sync_channel::<Result<()>>(1);
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        let thread = std::thread::Builder::new()
            .name("nectada-vcam-host".to_string())
            .spawn(move || {
                let com_owned = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                if let Err(err) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) } {
                    if com_owned {
                        unsafe { CoUninitialize() };
                    }
                    let _ = ready_tx.send(
                        Err(err).context("MFStartup failed while starting NectAda virtual camera"),
                    );
                    return;
                }

                let friendly = to_wide_null(VCAM_FRIENDLY_NAME);
                let clsid_str = to_wide_null(VCAM_CLSID_STR);
                let vcam = match unsafe {
                    MFCreateVirtualCamera(
                        MFVirtualCameraType_SoftwareCameraSource,
                        MFVirtualCameraLifetime_Session,
                        MFVirtualCameraAccess_CurrentUser,
                        PCWSTR(friendly.as_ptr()),
                        PCWSTR(clsid_str.as_ptr()),
                        None,
                    )
                } {
                    Ok(v) => v,
                    Err(err) => {
                        unsafe {
                            let _ = MFShutdown();
                            if com_owned {
                                CoUninitialize();
                            }
                        }
                        let _ = ready_tx.send(Err(err).context(
                            "MFCreateVirtualCamera failed (requires Windows 11 and HKLM-registered CLSID)",
                        ));
                        return;
                    }
                };

                if let Err(err) = unsafe { vcam.Start(None) } {
                    unsafe {
                        let _ = vcam.Remove();
                        drop(vcam);
                        let _ = MFShutdown();
                        if com_owned {
                            CoUninitialize();
                        }
                    }
                    let _ = ready_tx.send(Err(err).context("IMFVirtualCamera::Start failed"));
                    return;
                }

                let _ = ready_tx.send(Ok(()));
                // Keep IMFVirtualCamera alive on this MTA thread until stop/drop.
                let _ = stop_rx.recv();

                unsafe {
                    let _ = vcam.Stop();
                    let _ = vcam.Remove();
                    drop(vcam);
                    let _ = MFShutdown();
                    if com_owned {
                        CoUninitialize();
                    }
                }
            })
            .context("failed to spawn nectada-vcam-host thread")?;

        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Self {
                stop_tx: Some(stop_tx),
                thread: Some(thread),
            }),
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                anyhow::bail!("nectada-vcam-host thread exited before reporting status")
            }
        }
    }

    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for VirtualCameraHost {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFMediaSource, MFCreateAttributes, MFCreateSourceReaderFromMediaSource,
        MFEnumDeviceSources, MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
        MF_SOURCE_READER_FIRST_VIDEO_STREAM,
    };
    use windows::Win32::System::Com::CoTaskMemFree;

    #[test]
    #[ignore = "requires live Windows 11 FrameServer & HKLM-registered nectada_vcam.dll"]
    fn live_vcam_start_and_enumerate() {
        let mut host = VirtualCameraHost::start().expect("VirtualCameraHost::start() failed");
        println!("VirtualCameraHost::start() SUCCEEDED!");

        unsafe {
            let mut attrs = None;
            MFCreateAttributes(&mut attrs, 1).expect("MFCreateAttributes");
            let attrs = attrs.unwrap();
            attrs
                .SetGUID(
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                    &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
                )
                .expect("SetGUID VIDCAP");

            let mut sources: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0u32;
            MFEnumDeviceSources(&attrs, &mut sources, &mut count)
                .expect("MFEnumDeviceSources failed");
            println!("MFEnumDeviceSources found {count} video capture devices:");

            let mut found_nectada = false;
            if !sources.is_null() {
                let slice = std::slice::from_raw_parts(sources, count as usize);
                for (i, item) in slice.iter().enumerate() {
                    if let Some(act) = item {
                        let mut name_ptr = windows::core::PWSTR::null();
                        let mut name_len = 0u32;
                        let name = if act
                            .GetAllocatedString(
                                &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                                &mut name_ptr,
                                &mut name_len,
                            )
                            .is_ok()
                        {
                            let s = name_ptr.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(name_ptr.0 as *const std::ffi::c_void));
                            s
                        } else {
                            "<unnamed>".to_string()
                        };
                        println!("  [{i}] {name}");
                        if name.starts_with(VCAM_FRIENDLY_NAME) {
                            found_nectada = true;
                            let src = act
                                .ActivateObject::<IMFMediaSource>()
                                .expect("ActivateObject failed");
                            println!("  -> ActivateObject(IMFMediaSource) SUCCEEDED!");
                            let reader = MFCreateSourceReaderFromMediaSource(&src, None)
                                .expect("MFCreateSourceReaderFromMediaSource failed");
                            println!("  -> MFCreateSourceReaderFromMediaSource SUCCEEDED!");

                            for attempt in 0..5 {
                                let mut actual_idx = 0u32;
                                let mut stream_flags = 0u32;
                                let mut ts = 0i64;
                                let mut sample = None;
                                let res = reader.ReadSample(
                                    MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32,
                                    0,
                                    Some(&mut actual_idx),
                                    Some(&mut stream_flags),
                                    Some(&mut ts),
                                    Some(&mut sample),
                                );
                                println!(
                                    "  -> ReadSample[{attempt}]: res={res:?} flags=0x{stream_flags:x} ts={ts} has_sample={}",
                                    sample.is_some()
                                );
                                if let Some(s) = sample {
                                    let total_len = s.GetTotalLength().unwrap_or(0);
                                    println!("     GOT LIVE FRAME! bytes={total_len}");
                                    assert!(total_len > 0);
                                    break;
                                }
                            }
                            drop(reader);
                            let _ = src.Shutdown();
                        }
                    }
                }
                for item in std::slice::from_raw_parts_mut(sources, count as usize) {
                    drop(item.take());
                }
                CoTaskMemFree(Some(sources as *const std::ffi::c_void));
            }
            host.stop();
            assert!(found_nectada, "NectAda Camera not found in MFEnumDeviceSources!");
        }
    }
}
