//! 连接配置：本地 JSON 持久化。
//!
//! 密码**不**进这个结构、也不落盘：连接时临时输入，后续版本再接系统钥匙串
//! （Windows 凭据管理器 / macOS Keychain / Linux Secret Service）。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub domain: String,
    #[serde(default = "default_width")]
    pub desktop_width: u16,
    #[serde(default = "default_height")]
    pub desktop_height: u16,
}

fn default_port() -> u16 {
    3389
}

fn default_width() -> u16 {
    1920
}

fn default_height() -> u16 {
    1080
}

impl ConnectionProfile {
    pub fn new(name: impl Into<String>, host: impl Into<String>) -> Self {
        Self {
            id: new_id(),
            name: name.into(),
            host: host.into(),
            port: default_port(),
            username: String::new(),
            domain: String::new(),
            desktop_width: default_width(),
            desktop_height: default_height(),
        }
    }

    /// 列表/标签上显示的标题：优先用名称，空名称退回主机名。
    pub fn title(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.host
        } else {
            &self.name
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.host.trim().is_empty() {
            return Err("主机不能为空".to_owned());
        }
        if self.port == 0 {
            return Err("端口不能为 0".to_owned());
        }
        if self.desktop_width < 320 || self.desktop_height < 240 {
            return Err("桌面尺寸太小（至少 320×240）".to_owned());
        }
        Ok(())
    }
}

fn new_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("p{:x}-{:x}", nanos, std::process::id())
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProfileStore {
    #[serde(default)]
    pub profiles: Vec<ConnectionProfile>,
}

impl ProfileStore {
    /// 从指定路径加载；文件不存在时返回空配置（首次运行）。
    pub fn load_from(path: &PathBuf) -> anyhow::Result<Self> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.into()),
        }
    }

    /// 保存到指定路径，自动创建父目录。先写临时文件再改名，避免写一半损坏。
    pub fn save_to(&self, path: &PathBuf) -> anyhow::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// 默认配置路径：各平台配置目录下的 `TabDesk/profiles.json`。
pub fn default_config_path() -> Option<PathBuf> {
    directories::ProjectDirs::from("", "", "TabDesk")
        .map(|dirs| dirs.config_dir().join("profiles.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("tabdesk-test-{}-{}.json", std::process::id(), tag))
    }

    #[test]
    fn profile_roundtrip_via_json_file() {
        let path = temp_path("roundtrip");
        let mut profile = ConnectionProfile::new("办公室电脑", "192.168.1.10");
        profile.username = "alice".to_owned();
        profile.domain = "CORP".to_owned();
        profile.port = 3390;
        let store = ProfileStore {
            profiles: vec![profile.clone()],
        };
        store.save_to(&path).expect("save");
        let loaded = ProfileStore::load_from(&path).expect("load");
        assert_eq!(loaded.profiles, vec![profile]);
        let _ = fs::remove_file(&path);
    }

    #[test]
    fn missing_file_loads_as_empty() {
        let path = temp_path("missing-xyz");
        let _ = fs::remove_file(&path);
        let loaded = ProfileStore::load_from(&path).expect("load missing");
        assert!(loaded.profiles.is_empty());
    }

    #[test]
    fn saved_json_contains_no_password_field() {
        let store = ProfileStore {
            profiles: vec![ConnectionProfile::new("a", "host")],
        };
        let json = serde_json::to_string(&store).expect("serialize");
        assert!(!json.to_lowercase().contains("password"));
    }

    #[test]
    fn validate_rejects_empty_host() {
        let profile = ConnectionProfile::new("a", "  ");
        assert!(profile.validate().is_err());
    }
}
