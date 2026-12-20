use std::path::Path;

pub const BACKGROUND_ARG: &str = "--background";

#[cfg(windows)]
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
#[cfg(windows)]
const RUN_VALUE_NAME: &str = "NectAda";

/// Formats the Windows Run registry command line for launching NectAda silently in the tray.
pub fn format_startup_command(exe_path: &Path) -> String {
    format!("\"{}\" {}", exe_path.display(), BACKGROUND_ARG)
}

#[cfg(windows)]
mod win_impl {
    use super::{format_startup_command, RUN_SUBKEY, RUN_VALUE_NAME};
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
        RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE,
        REG_SZ,
    };

    struct RegKeyGuard(HKEY);

    impl Drop for RegKeyGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn to_wide_null(value: &str) -> Vec<u16> {
        OsStr::new(value)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn is_launch_on_startup_enabled() -> Result<bool, String> {
        let subkey = to_wide_null(RUN_SUBKEY);
        let value_name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = HKEY::default();

        let status = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                KEY_READ,
                &mut hkey,
            )
        };

        if status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if status != ERROR_SUCCESS {
            return Err(format!("Failed to open Windows Run key: {:?}", status));
        }
        let _guard = RegKeyGuard(hkey);

        let mut data_len: u32 = 0;
        let query_status = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                None,
                None,
                Some(&mut data_len),
            )
        };

        if query_status == ERROR_FILE_NOT_FOUND {
            return Ok(false);
        }
        if query_status != ERROR_SUCCESS {
            return Err(format!(
                "Failed to query Windows Run value: {:?}",
                query_status
            ));
        }

        Ok(data_len > 0)
    }

    pub fn set_launch_on_startup(enabled: bool) -> Result<(), String> {
        let subkey = to_wide_null(RUN_SUBKEY);
        let value_name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = HKEY::default();

        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                0,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };

        if status != ERROR_SUCCESS {
            return Err(format!(
                "Failed to open/create Windows Run key: {:?}",
                status
            ));
        }
        let _guard = RegKeyGuard(hkey);

        if enabled {
            let exe = std::env::current_exe()
                .map_err(|e| format!("Failed to resolve executable path: {e}"))?;
            let command = format_startup_command(&exe);
            let wide_cmd = to_wide_null(&command);
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    wide_cmd.as_ptr() as *const u8,
                    wide_cmd.len() * std::mem::size_of::<u16>(),
                )
            };

            let set_status = unsafe {
                RegSetValueExW(
                    hkey,
                    PCWSTR(value_name.as_ptr()),
                    0,
                    REG_SZ,
                    Some(bytes),
                )
            };
            if set_status != ERROR_SUCCESS {
                return Err(format!(
                    "Failed to write Windows Run value: {:?}",
                    set_status
                ));
            }
        } else {
            let del_status = unsafe { RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr())) };
            if del_status != ERROR_SUCCESS && del_status != ERROR_FILE_NOT_FOUND {
                return Err(format!(
                    "Failed to remove Windows Run value: {:?}",
                    del_status
                ));
            }
        }

        Ok(())
    }
}

pub fn is_launch_on_startup_enabled() -> Result<bool, String> {
    #[cfg(windows)]
    {
        win_impl::is_launch_on_startup_enabled()
    }
    #[cfg(not(windows))]
    {
        Ok(false)
    }
}

pub fn set_launch_on_startup(enabled: bool) -> Result<(), String> {
    #[cfg(windows)]
    {
        win_impl::set_launch_on_startup(enabled)
    }
    #[cfg(not(windows))]
    {
        let _ = enabled;
        Err("Launch on startup is only supported on Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn startup_command_quotes_exe_and_passes_background_flag() {
        let exe = PathBuf::from(r"C:\Users\latif\AppData\Local\Programs\NectAda\NectAda.exe");
        assert_eq!(
            format_startup_command(&exe),
            r#""C:\Users\latif\AppData\Local\Programs\NectAda\NectAda.exe" --background"#
        );
    }
}
