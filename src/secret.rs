//! 记住密码：存系统钥匙串（Windows 凭据管理器 / macOS Keychain /
//! Linux Secret Service），`profiles.json` 里永远没有密码。
//!
//! 钥匙串不可用（Linux 没跑 Secret Service 等）时所有操作返回 Err，
//! 界面降级为每次连接手动输入并给出提示，不崩溃。

/// 密码存储抽象。逻辑层只依赖这个 trait，单测用内存 mock，
/// 不真写系统钥匙串。
pub trait SecretStore: Send {
    /// 取已记住的密码；没记住返回 Ok(None)。
    fn get(&self, profile_id: &str) -> Result<Option<String>, String>;
    fn set(&self, profile_id: &str, password: &str) -> Result<(), String>;
    /// 删除条目；本来就没有也算成功。
    fn delete(&self, profile_id: &str) -> Result<(), String>;
}

/// 按「记住密码」勾选状态落盘：勾选则存，取消则删。
/// 返回 Err 时调用方应提示用户，但不阻止本次连接。
pub fn apply_remember(
    store: &dyn SecretStore,
    profile_id: &str,
    password: &str,
    remember: bool,
) -> Result<(), String> {
    if remember {
        store.set(profile_id, password)
    } else {
        store.delete(profile_id)
    }
}

#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
mod keyring_store {
    use super::SecretStore;

    const SERVICE: &str = "TabDesk";

    pub struct KeyringStore;

    fn entry(profile_id: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, profile_id).map_err(|e| e.to_string())
    }

    impl SecretStore for KeyringStore {
        fn get(&self, profile_id: &str) -> Result<Option<String>, String> {
            match entry(profile_id)?.get_password() {
                Ok(password) => Ok(Some(password)),
                Err(keyring::Error::NoEntry) => Ok(None),
                Err(e) => Err(e.to_string()),
            }
        }

        fn set(&self, profile_id: &str, password: &str) -> Result<(), String> {
            entry(profile_id)?
                .set_password(password)
                .map_err(|e| e.to_string())
        }

        fn delete(&self, profile_id: &str) -> Result<(), String> {
            match entry(profile_id)?.delete_credential() {
                Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
                Err(e) => Err(e.to_string()),
            }
        }
    }
}

/// 没有可用钥匙串后端的平台：所有操作报错，界面走手动输入。
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod keyring_store {
    use super::SecretStore;

    pub struct KeyringStore;

    impl SecretStore for KeyringStore {
        fn get(&self, _profile_id: &str) -> Result<Option<String>, String> {
            Err("当前平台没有系统钥匙串后端".to_owned())
        }
        fn set(&self, _profile_id: &str, _password: &str) -> Result<(), String> {
            Err("当前平台没有系统钥匙串后端".to_owned())
        }
        fn delete(&self, _profile_id: &str) -> Result<(), String> {
            Ok(())
        }
    }
}

pub fn default_store() -> Box<dyn SecretStore> {
    Box::new(keyring_store::KeyringStore)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct MockStore {
        entries: Mutex<HashMap<String, String>>,
        fail: bool,
    }

    impl SecretStore for MockStore {
        fn get(&self, profile_id: &str) -> Result<Option<String>, String> {
            if self.fail {
                return Err("钥匙串不可用".to_owned());
            }
            Ok(self.entries.lock().unwrap().get(profile_id).cloned())
        }
        fn set(&self, profile_id: &str, password: &str) -> Result<(), String> {
            if self.fail {
                return Err("钥匙串不可用".to_owned());
            }
            self.entries
                .lock()
                .unwrap()
                .insert(profile_id.to_owned(), password.to_owned());
            Ok(())
        }
        fn delete(&self, profile_id: &str) -> Result<(), String> {
            if self.fail {
                return Err("钥匙串不可用".to_owned());
            }
            self.entries.lock().unwrap().remove(profile_id);
            Ok(())
        }
    }

    #[test]
    fn remember_then_load_roundtrip() {
        let store = MockStore::default();
        apply_remember(&store, "p1", "s3cret", true).unwrap();
        assert_eq!(store.get("p1").unwrap().as_deref(), Some("s3cret"));
    }

    #[test]
    fn unchecking_remember_deletes_entry() {
        let store = MockStore::default();
        apply_remember(&store, "p1", "s3cret", true).unwrap();
        apply_remember(&store, "p1", "s3cret", false).unwrap();
        assert_eq!(store.get("p1").unwrap(), None);
    }

    #[test]
    fn delete_missing_entry_is_ok() {
        let store = MockStore::default();
        assert!(store.delete("nope").is_ok());
        assert_eq!(store.get("nope").unwrap(), None);
    }

    #[test]
    fn unavailable_store_reports_error_not_panic() {
        let store = MockStore {
            fail: true,
            ..Default::default()
        };
        assert!(apply_remember(&store, "p1", "x", true).is_err());
        assert!(store.get("p1").is_err());
    }

    #[test]
    fn entries_are_per_profile() {
        let store = MockStore::default();
        apply_remember(&store, "p1", "one", true).unwrap();
        apply_remember(&store, "p2", "two", true).unwrap();
        store.delete("p1").unwrap();
        assert_eq!(store.get("p1").unwrap(), None);
        assert_eq!(store.get("p2").unwrap().as_deref(), Some("two"));
    }
}
