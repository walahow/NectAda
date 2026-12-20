//! NectAda Windows 11 Virtual Camera (`MFCreateVirtualCamera`) and shared-memory
//! NV12 triple-buffer contract.

pub mod shm;

#[cfg(windows)]
pub mod com;

#[cfg(windows)]
pub use com::{
    is_vcam_registered, register_virtual_camera, register_virtual_camera_hklm,
    unregister_virtual_camera, VirtualCameraHandle,
};

/// Stable COM CLSID for the NectAda software virtual camera source.
pub const VCAM_CLSID_STR: &str = "{9E7CADA0-1080-430F-9F01-4E4543544144}";

/// Display name exposed to OBS, Discord, browsers, and Windows Camera app.
pub const VCAM_FRIENDLY_NAME: &str = "NectAda Camera";

#[cfg(windows)]
pub const VCAM_CLSID: windows::core::GUID =
    windows::core::GUID::from_u128(0x9E7C_ADA0_1080_430F_9F01_4E45_4354_4144);

#[cfg(not(windows))]
pub fn is_vcam_registered() -> bool {
    false
}

#[cfg(not(windows))]
pub fn register_virtual_camera() -> anyhow::Result<()> {
    anyhow::bail!("virtual camera is only supported on Windows 11")
}

#[cfg(not(windows))]
pub fn register_virtual_camera_hklm() -> anyhow::Result<()> {
    anyhow::bail!("virtual camera is only supported on Windows 11")
}
