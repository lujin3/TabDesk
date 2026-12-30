//! 连接配置：本地 JSON 持久化。
//!
//! 密码**不**进这个结构、也不落盘到 JSON：勾选「记住密码」时存系统
//! 钥匙串（见 secret.rs），否则每次连接时临时输入。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 显示分辨率模式（参考 1Remote 的选项）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DisplayMode {
    /// 适应窗口大小：按窗口尺寸连接，窗口 resize 时通知远程改尺寸。
    #[default]
    FitWindow,
    /// 自定义分辨率，画面拉伸填满窗口（不保持比例）。
    CustomStretch,
    /// 自定义分辨率，等比居中（letterbox），不随窗口改尺寸。
    CustomFixed,
    /// 本机屏幕分辨率，画面拉伸填满窗口。
    ScreenStretch,
    /// 本机屏幕分辨率，等比居中，不随窗口改尺寸。
    ScreenFixed,
}

impl DisplayMode {
    pub fn is_stretch(self) -> bool {
        matches!(self, Self::CustomStretch | Self::ScreenStretch)
    }

    /// 画面是否填满中央区（无黑边）：拉伸模式，以及适应窗口模式
    /// （远程尺寸本就按中央区请求，填满只消除取整/服务端微调
    /// 造成的细黑边；服务端拒绝动态分辨率时会有轻微拉伸）。
    pub fn fills_central(self) -> bool {
        self.is_stretch() || self.follows_window()
    }

    /// 是否随窗口尺寸自适应（发 Resize）。
    pub fn follows_window(self) -> bool {
        matches!(self, Self::FitWindow)
    }

    pub fn is_custom(self) -> bool {
        matches!(self, Self::CustomStretch | Self::CustomFixed)
    }

    /// 表单下拉的顺序即此数组顺序。
    pub const ALL: [Self; 5] = [
        Self::FitWindow,
        Self::CustomStretch,
        Self::CustomFixed,
        Self::ScreenStretch,
        Self::ScreenFixed,
    ];

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }
}

/// 缩放百分比可选值（表单下拉）。
pub const SCALE_OPTIONS: [u32; 5] = [100, 125, 150, 175, 200];

/// device scale factor 只允许 100/140/180，按缩放百分比映射。
pub fn device_scale_factor(scale_percent: u32) -> u32 {
    match scale_percent {
        0..=100 => 100,
        101..=150 => 140,
        _ => 180,
    }
}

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
    /// 显示设置：分辨率模式 + 自定义宽高 + 缩放百分比。
    /// 旧版 profiles.json 没有这些字段，serde default 补齐；
    /// 更旧的 desktop_width/height 字段会被 serde 忽略。
    #[serde(default)]
    pub display_mode: DisplayMode,
    #[serde(default = "default_custom_width")]
    pub custom_width: u16,
    #[serde(default = "default_custom_height")]
    pub custom_height: u16,
    #[serde(default = "default_scale_percent")]
    pub scale_percent: u32,
}

fn default_port() -> u16 {
    3389
}

fn default_custom_width() -> u16 {
    1920
}

fn default_custom_height() -> u16 {
    1080
}

fn default_scale_percent() -> u32 {
    100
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
            display_mode: DisplayMode::default(),
            custom_width: default_custom_width(),
            custom_height: default_custom_height(),
            scale_percent: default_scale_percent(),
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
        if self.display_mode.is_custom() && (self.custom_width < 320 || self.custom_height < 240) {
            return Err("自定义分辨率至少 320×240".to_owned());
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

/// 免安装（便携）模式标记：exe 同目录有 `portable.txt` 时，
/// 配置就存在 exe 同目录的 `profiles.json`，整个文件夹拷走即可用。
pub fn portable_config_path(exe_dir: &std::path::Path) -> Option<PathBuf> {
    if exe_dir.join("portable.txt").exists() {
        Some(exe_dir.join("profiles.json"))
    } else {
        None
    }
}

/// 默认配置路径：便携模式用 exe 同目录，否则各平台配置目录下的
/// `TabDesk/profiles.json`。
pub fn default_config_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            if let Some(path) = portable_config_path(dir) {
                return Some(path);
            }
        }
    }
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
    fn portable_marker_switches_config_to_exe_dir() {
        let dir = std::env::temp_dir().join(format!("tabdesk-portable-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        assert_eq!(portable_config_path(&dir), None);
        fs::write(dir.join("portable.txt"), "").expect("marker");
        assert_eq!(portable_config_path(&dir), Some(dir.join("profiles.json")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_json_without_display_fields_gets_defaults() {
        let json = r#"{"profiles":[{"id":"p1","name":"a","host":"h","port":3389,"username":"u","domain":""}]}"#;
        let store: ProfileStore = serde_json::from_str(json).expect("parse old json");
        let profile = &store.profiles[0];
        assert_eq!(profile.display_mode, DisplayMode::FitWindow);
        assert_eq!(profile.custom_width, 1920);
        assert_eq!(profile.custom_height, 1080);
        assert_eq!(profile.scale_percent, 100);
    }

    #[test]
    fn display_settings_roundtrip() {
        let mut profile = ConnectionProfile::new("a", "host");
        profile.display_mode = DisplayMode::CustomFixed;
        profile.custom_width = 2560;
        profile.custom_height = 1440;
        profile.scale_percent = 150;
        let json = serde_json::to_string(&profile).expect("serialize");
        let loaded: ConnectionProfile = serde_json::from_str(&json).expect("parse");
        assert_eq!(loaded, profile);
    }

    #[test]
    fn device_scale_factor_mapping() {
        assert_eq!(device_scale_factor(100), 100);
        assert_eq!(device_scale_factor(125), 140);
        assert_eq!(device_scale_factor(150), 140);
        assert_eq!(device_scale_factor(175), 180);
        assert_eq!(device_scale_factor(200), 180);
    }

    #[test]
    fn validate_rejects_empty_host() {
        let profile = ConnectionProfile::new("a", "  ");
        assert!(profile.validate().is_err());
    }
}
