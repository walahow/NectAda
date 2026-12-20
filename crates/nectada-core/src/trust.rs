//! Persistent PC client identity and paired Android device PSK store.
//! Stored under `%LOCALAPPDATA%\NectAda\trust_store.json` with a protected DACL
//! restricted to `SYSTEM`, `Administrators`, and the current Windows user SID.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use nectada_proto::crypto::{b64_decode_fixed, b64_encode, generate_hex_id, KEY_LEN};
use serde::{Deserialize, Serialize};
use tracing::warn;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedDeviceInfo {
    pub device_id: String,
    pub device_name: String,
    pub paired_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPhone {
    device_id: String,
    device_name: String,
    psk_b64: String,
    paired_at_unix: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct TrustFile {
    client_id: String,
    #[serde(default)]
    devices: HashMap<String, StoredPhone>,
}

pub struct TrustStore {
    path: PathBuf,
    data: TrustFile,
}

impl TrustStore {
    pub fn default_path() -> PathBuf {
        #[cfg(windows)]
        {
            let base = std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            base.join("NectAda").join("trust_store.json")
        }
        #[cfg(not(windows))]
        {
            let base = std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            base.join(".config").join("nectada").join("trust_store.json")
        }
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        if let Ok(bytes) = std::fs::read(&path) {
            if let Ok(parsed) = serde_json::from_slice::<TrustFile>(&bytes) {
                if !parsed.client_id.is_empty() {
                    return Self { path, data: parsed };
                }
            }
        }
        let store = Self {
            path,
            data: TrustFile {
                client_id: generate_hex_id(),
                devices: HashMap::new(),
            },
        };
        if let Err(err) = store.persist() {
            warn!("failed to initialize trust store on disk: {err:#}");
        }
        store
    }

    pub fn client_id(&self) -> &str {
        &self.data.client_id
    }

    pub fn has_any_psk(&self) -> bool {
        !self.data.devices.is_empty()
    }

    pub fn get_psk(&self, device_id: &str) -> Option<[u8; KEY_LEN]> {
        let entry = self.data.devices.get(device_id)?;
        b64_decode_fixed::<KEY_LEN>(&entry.psk_b64).ok()
    }

    pub fn list_devices(&self) -> Vec<TrustedDeviceInfo> {
        let mut list: Vec<TrustedDeviceInfo> = self
            .data
            .devices
            .values()
            .map(|d| TrustedDeviceInfo {
                device_id: d.device_id.clone(),
                device_name: d.device_name.clone(),
                paired_at_unix: d.paired_at_unix,
            })
            .collect();
        list.sort_by(|a, b| b.paired_at_unix.cmp(&a.paired_at_unix));
        list
    }

    pub fn save_device(
        &mut self,
        device_id: &str,
        device_name: &str,
        psk: &[u8; KEY_LEN],
    ) -> Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.data.devices.insert(
            device_id.to_string(),
            StoredPhone {
                device_id: device_id.to_string(),
                device_name: device_name.to_string(),
                psk_b64: b64_encode(psk),
                paired_at_unix: now,
            },
        );
        self.persist()
    }

    pub fn remove_device(&mut self, device_id: &str) -> Result<()> {
        self.data.devices.remove(device_id);
        self.persist()
    }

    pub fn clear_all(&mut self) -> Result<()> {
        self.data.devices.clear();
        self.persist()
    }

    fn persist(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("failed to create {}", parent.display()))?;
            #[cfg(windows)]
            let _ = restrict_path_to_current_user(parent);
        }
        let json = serde_json::to_vec_pretty(&self.data)?;
        std::fs::write(&self.path, json)
            .with_context(|| format!("failed to write {}", self.path.display()))?;
        #[cfg(windows)]
        let _ = restrict_path_to_current_user(&self.path);
        Ok(())
    }
}

/// Query the current process user's Windows SID string (e.g. `S-1-5-21-...`).
#[cfg(windows)]
pub fn current_user_sid_string() -> Option<String> {
    use std::ffi::c_void;
    use windows::core::PWSTR;
    use windows::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return None;
        }
        let mut needed = 0u32;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            Some(buf.as_mut_ptr() as *mut c_void),
            needed,
            &mut needed,
        )
        .is_ok();
        let _ = CloseHandle(token);
        if !ok {
            return None;
        }
        let user = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut sid_str = PWSTR::null();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_str).is_err() || sid_str.is_null() {
            return None;
        }
        let s = sid_str.to_string().ok();
        let _ = LocalFree(HLOCAL(sid_str.0 as *mut c_void));
        s
    }
}

#[cfg(windows)]
fn restrict_path_to_current_user(path: &Path) -> Result<()> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SetNamedSecurityInfoW,
        SDDL_REVISION_1, SE_FILE_OBJECT,
    };
    use windows::Win32::Security::{
        GetSecurityDescriptorDacl, ACL, DACL_SECURITY_INFORMATION,
        PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };

    let Some(sid) = current_user_sid_string() else {
        return Ok(());
    };
    let sddl = format!("D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)(A;OICI;FA;;;{sid})");
    let sddl_w: Vec<u16> = sddl.encode_utf16().chain(std::iter::once(0)).collect();
    let path_w: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let mut sd = PSECURITY_DESCRIPTOR::default();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .is_err()
            || sd.0.is_null()
        {
            return Ok(());
        }
        let mut dacl_present = windows::Win32::Foundation::BOOL(0);
        let mut dacl_defaulted = windows::Win32::Foundation::BOOL(0);
        let mut dacl: *mut ACL = std::ptr::null_mut();
        if GetSecurityDescriptorDacl(sd, &mut dacl_present, &mut dacl, &mut dacl_defaulted).is_ok()
            && dacl_present.as_bool()
        {
            let _ = SetNamedSecurityInfoW(
                PCWSTR(path_w.as_ptr()),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                None,
                None,
                Some(dacl),
                None,
            );
        }
        let _ = LocalFree(HLOCAL(sd.0));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_store_roundtrips_devices_and_psks() {
        let tmp = std::env::temp_dir().join(format!("nectada_trust_test_{}.json", generate_hex_id()));
        {
            let mut store = TrustStore::load_from(tmp.clone());
            assert_eq!(store.client_id().len(), 32);
            assert!(!store.has_any_psk());
            let psk = [0xABu8; KEY_LEN];
            store.save_device("dev-123", "Infinix X6886", &psk).unwrap();
            assert_eq!(store.get_psk("dev-123"), Some(psk));
            assert_eq!(store.list_devices().len(), 1);
        }
        {
            let mut reloaded = TrustStore::load_from(tmp.clone());
            assert_eq!(reloaded.get_psk("dev-123"), Some([0xABu8; KEY_LEN]));
            reloaded.remove_device("dev-123").unwrap();
            assert!(reloaded.get_psk("dev-123").is_none());
        }
        let _ = std::fs::remove_file(tmp);
    }
}
