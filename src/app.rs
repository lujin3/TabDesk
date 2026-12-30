//! 应用状态：连接列表、标签列表、当前标签、编辑表单、密码输入。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use crate::profile::{ConnectionProfile, DisplayMode, ProfileStore, default_config_path};
use crate::secret::{SecretStore, apply_remember, default_store};
use crate::session::Session;

/// 关闭一个标签后应该选中哪个标签（纯逻辑，便于单测）。
///
/// - 关闭的不是当前标签：当前标签索引按移除位置平移；
/// - 关闭的是当前标签：优先选右侧相邻，其次左侧；
/// - 没有标签了：None。
pub fn next_active_after_close(
    tab_count_before: usize,
    closed: usize,
    active: Option<usize>,
) -> Option<usize> {
    if tab_count_before <= 1 {
        return None;
    }
    let active = active?;
    if closed < active {
        Some(active - 1)
    } else if closed > active {
        Some(active)
    } else if closed + 1 < tab_count_before {
        Some(closed) // 右侧相邻顶上来，索引不变
    } else {
        Some(closed - 1) // 关的是最后一个，选左侧
    }
}

/// 新增/编辑连接的表单草稿（数字字段用字符串，方便输入中间状态）。
#[derive(Debug, Clone)]
pub struct ProfileForm {
    /// Some(id) = 编辑已有连接，None = 新增。
    pub editing_id: Option<String>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    pub domain: String,
    /// 「记住密码」勾选：已记住时取消勾选保存会清除；
    /// 未记住时勾选表示下次输密码时默认记住（密码框预勾选）。
    pub remember: bool,
    pub display_mode: DisplayMode,
    pub custom_width: String,
    pub custom_height: String,
    pub scale_percent: u32,
}

impl Default for ProfileForm {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            host: String::new(),
            port: "3389".to_owned(),
            username: String::new(),
            domain: String::new(),
            remember: false,
            display_mode: DisplayMode::default(),
            custom_width: "1920".to_owned(),
            custom_height: "1080".to_owned(),
            scale_percent: 100,
        }
    }
}

impl ProfileForm {
    pub fn from_profile(profile: &ConnectionProfile) -> Self {
        Self {
            editing_id: Some(profile.id.clone()),
            name: profile.name.clone(),
            host: profile.host.clone(),
            port: profile.port.to_string(),
            username: profile.username.clone(),
            domain: profile.domain.clone(),
            remember: false,
            display_mode: profile.display_mode,
            custom_width: profile.custom_width.to_string(),
            custom_height: profile.custom_height.to_string(),
            scale_percent: profile.scale_percent,
        }
    }

    pub fn to_profile(&self) -> Result<ConnectionProfile, String> {
        let mut profile = match &self.editing_id {
            Some(id) => {
                let mut p = ConnectionProfile::new(self.name.trim(), self.host.trim());
                p.id = id.clone();
                p
            }
            None => ConnectionProfile::new(self.name.trim(), self.host.trim()),
        };
        profile.port = self
            .port
            .trim()
            .parse()
            .map_err(|_| "端口必须是数字".to_owned())?;
        profile.username = self.username.trim().to_owned();
        profile.domain = self.domain.trim().to_owned();
        profile.display_mode = self.display_mode;
        profile.custom_width = self
            .custom_width
            .trim()
            .parse()
            .map_err(|_| "自定义宽度必须是数字".to_owned())?;
        profile.custom_height = self
            .custom_height
            .trim()
            .parse()
            .map_err(|_| "自定义高度必须是数字".to_owned())?;
        profile.scale_percent = self.scale_percent;
        profile.validate()?;
        Ok(profile)
    }
}

/// 等待输入密码的连接（新建标签或重连已有标签）。
#[derive(Debug, Clone)]
pub struct PasswordPrompt {
    pub profile_id: String,
    /// Some(idx) = 重连这个标签，None = 新开标签。
    pub reconnect_tab: Option<usize>,
    /// 「记住密码」勾选状态。
    pub remember: bool,
}

pub struct App {
    pub store: ProfileStore,
    pub config_path: Option<PathBuf>,
    pub tabs: Vec<Session>,
    pub active_tab: Option<usize>,
    next_tab_id: u64,

    /// 是否显示「新连接」卡片页（点顶部 ＋ 打开；切到桌面 tab 时关闭）。
    pub show_home: bool,
    /// 表单打开时为 Some。
    pub form: Option<ProfileForm>,
    /// 等待输入密码的连接（密码不进 profiles.json；
    /// 勾选记住时存系统钥匙串）。
    pub password_prompt: Option<PasswordPrompt>,
    pub password_input: String,
    pub secret_store: Box<dyn SecretStore>,
    /// 已确认钥匙串里有密码的连接 id（启动时查一次，之后随存/删更新）。
    pub remembered: HashSet<String>,
    /// remembered 是否已探测（启动时不查钥匙串，窗口显示后首次
    /// refresh 再查，避免冷启动被钥匙串拖慢）。
    pub remembered_probed: bool,
    /// 钥匙串不可用时的说明（界面提示，降级为每次手动输入）。
    pub secret_unavailable: Option<String>,

    /// 当前是否全屏（main.rs 同步窗口状态）。
    pub fullscreen: bool,
    /// 表单里勾了「记住密码」但还没存过密码的连接 id：
    /// 密码框打开时预勾选，存/删密码后清掉。
    pub remember_pref: HashSet<String>,

    /// 键盘/鼠标是否被远程桌面捕获（点击画面进入，Esc 退出）。
    pub captured: bool,
    /// 画面区物理像素大小（main.rs 按窗口尺寸更新），新连接的初始
    /// 桌面尺寸用它，不用用户在连接配置里填宽高。
    pub desktop_size_px: (u16, u16),
    /// 本机屏幕分辨率（main.rs 从窗口所在显示器更新），
    /// 「屏幕分辨率」模式连接时用；拿不到时退回窗口尺寸。
    pub screen_size_px: (u16, u16),

    pub message: Option<String>,
}

impl App {
    pub fn new() -> Self {
        let config_path = default_config_path();
        let store = config_path
            .as_ref()
            .and_then(|path| ProfileStore::load_from(path).ok())
            .unwrap_or_default();
        let secret_store = default_store();
        Self {
            store,
            config_path,
            tabs: Vec::new(),
            active_tab: None,
            next_tab_id: 1,
            show_home: true,
            form: None,
            password_prompt: None,
            password_input: String::new(),
            secret_store,
            remembered: HashSet::new(),
            remembered_probed: false,
            secret_unavailable: None,
            fullscreen: false,
            remember_pref: HashSet::new(),
            captured: false,
            desktop_size_px: (1024, 700),
            screen_size_px: (1920, 1080),
            message: None,
        }
    }

    pub fn save_profiles(&mut self) {
        if let Some(path) = &self.config_path
            && let Err(e) = self.store.save_to(path)
        {
            self.message = Some(format!("保存连接配置失败：{e}"));
        }
    }

    pub fn active_session(&mut self) -> Option<&mut Session> {
        let idx = self.active_tab?;
        self.tabs.get_mut(idx)
    }

    /// 探测哪些连接在钥匙串里存了密码（只查一次，窗口显示后调用）。
    pub fn probe_remembered(&mut self) {
        if self.remembered_probed {
            return;
        }
        self.remembered_probed = true;
        for profile in &self.store.profiles {
            match self.secret_store.get(&profile.id) {
                Ok(Some(_)) => {
                    self.remembered.insert(profile.id.clone());
                }
                Ok(None) => {}
                Err(e) => {
                    self.secret_unavailable =
                        Some(format!("系统钥匙串不可用，密码需每次输入：{e}"));
                    break;
                }
            }
        }
    }

    /// 请求连接：钥匙串里有密码就直接连，没有就弹密码框。
    pub fn request_connect(&mut self, profile_id: &str, wake: &Arc<dyn Fn() + Send + Sync>) {
        let Some(profile) = self
            .store
            .profiles
            .iter()
            .find(|p| p.id == profile_id)
            .cloned()
        else {
            return;
        };
        self.probe_remembered();
        if self.remembered.contains(profile_id) {
            match self.secret_store.get(profile_id) {
                Ok(Some(password)) => {
                    self.open_tab(&profile, &password, Arc::clone(wake));
                    return;
                }
                Ok(None) => {
                    self.remembered.remove(profile_id);
                }
                Err(e) => {
                    self.secret_unavailable =
                        Some(format!("系统钥匙串不可用，密码需每次输入：{e}"));
                }
            }
        }
        self.password_prompt = Some(PasswordPrompt {
            profile_id: profile_id.to_owned(),
            reconnect_tab: None,
            remember: self.remember_pref.contains(profile_id),
        });
        self.password_input.clear();
    }

    /// 请求重连某个标签：有记住的密码直接重连，否则弹密码框。
    pub fn request_reconnect(&mut self, idx: usize, wake: &Arc<dyn Fn() + Send + Sync>) {
        let Some(session) = self.tabs.get(idx) else {
            return;
        };
        let profile = session.profile.clone();
        if self.remembered.contains(&profile.id) {
            match self.secret_store.get(&profile.id) {
                Ok(Some(password)) => {
                    self.reconnect_tab(idx, &password, Arc::clone(wake));
                    return;
                }
                Ok(None) => {
                    self.remembered.remove(&profile.id);
                }
                Err(e) => {
                    self.secret_unavailable =
                        Some(format!("系统钥匙串不可用，密码需每次输入：{e}"));
                }
            }
        }
        let remember = self.remember_pref.contains(&profile.id);
        self.password_prompt = Some(PasswordPrompt {
            profile_id: profile.id,
            reconnect_tab: Some(idx),
            remember,
        });
        self.password_input.clear();
    }

    /// 密码框点「连接」：按勾选存/删钥匙串，然后开标签或重连。
    /// 钥匙串失败只提示，不阻止本次连接。
    pub fn confirm_password(&mut self, wake: &Arc<dyn Fn() + Send + Sync>) {
        let Some(prompt) = self.password_prompt.take() else {
            return;
        };
        let password = std::mem::take(&mut self.password_input);
        self.remember_pref.remove(&prompt.profile_id);
        match apply_remember(
            self.secret_store.as_ref(),
            &prompt.profile_id,
            &password,
            prompt.remember,
        ) {
            Ok(()) => {
                if prompt.remember {
                    self.remembered.insert(prompt.profile_id.clone());
                } else {
                    self.remembered.remove(&prompt.profile_id);
                }
            }
            Err(e) => {
                self.secret_unavailable = Some(format!("系统钥匙串不可用，密码未保存：{e}"));
            }
        }
        match prompt.reconnect_tab {
            Some(idx) => self.reconnect_tab(idx, &password, Arc::clone(wake)),
            None => {
                if let Some(profile) = self
                    .store
                    .profiles
                    .iter()
                    .find(|p| p.id == prompt.profile_id)
                    .cloned()
                {
                    self.open_tab(&profile, &password, Arc::clone(wake));
                }
            }
        }
    }

    /// 删除连接配置，同时删它在钥匙串里的密码。
    pub fn delete_profile(&mut self, profile_id: &str) {
        self.store.profiles.retain(|p| p.id != profile_id);
        let _ = self.secret_store.delete(profile_id);
        self.remembered.remove(profile_id);
        self.remember_pref.remove(profile_id);
        self.save_profiles();
    }

    /// 清除某个连接记住的密码（密码改了/记错了时用）。
    pub fn forget_password(&mut self, profile_id: &str) {
        match self.secret_store.delete(profile_id) {
            Ok(()) => {
                self.remembered.remove(profile_id);
                self.remember_pref.remove(profile_id);
                self.message = None;
            }
            Err(e) => {
                self.message = Some(format!("清除记住的密码失败：{e}"));
            }
        }
    }

    /// 按显示模式定连接初始桌面尺寸。
    pub fn initial_desktop_size(&self, profile: &ConnectionProfile) -> (u16, u16) {
        match profile.display_mode {
            DisplayMode::FitWindow => self.desktop_size_px,
            DisplayMode::CustomStretch | DisplayMode::CustomFixed => (
                profile.custom_width.max(320),
                profile.custom_height.max(240),
            ),
            DisplayMode::ScreenStretch | DisplayMode::ScreenFixed => self.screen_size_px,
        }
    }

    /// 打开一个连接标签并切过去。切换前释放旧标签的按键。
    pub fn open_tab(
        &mut self,
        profile: &ConnectionProfile,
        password: &str,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        if let Some(session) = self.active_session() {
            session.release_all();
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        match Session::spawn(
            id,
            profile,
            password,
            self.initial_desktop_size(profile),
            wake,
        ) {
            Ok(session) => {
                self.tabs.push(session);
                self.active_tab = Some(self.tabs.len() - 1);
                self.show_home = false;
                self.end_capture();
                self.message = None;
            }
            Err(e) => {
                self.message = Some(format!("启动连接失败：{e}"));
            }
        }
    }

    pub fn reconnect_tab(&mut self, idx: usize, password: &str, wake: Arc<dyn Fn() + Send + Sync>) {
        let Some(old) = self.tabs.get(idx) else {
            return;
        };
        let profile = self
            .store
            .profiles
            .iter()
            .find(|p| p.id == old.profile.id)
            .cloned()
            .unwrap_or_else(|| old.profile.clone());
        self.tabs[idx].disconnect();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        match Session::spawn(
            id,
            &profile,
            password,
            self.initial_desktop_size(&profile),
            wake,
        ) {
            Ok(session) => {
                self.tabs[idx] = session;
                self.active_tab = Some(idx);
                self.show_home = false;
                self.end_capture();
                self.message = None;
            }
            Err(e) => {
                self.message = Some(format!("重连失败：{e}"));
            }
        }
    }

    pub fn switch_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        self.show_home = false;
        if self.active_tab == Some(idx) {
            return;
        }
        if let Some(session) = self.active_session() {
            session.release_all();
        }
        self.active_tab = Some(idx);
        self.end_capture();
    }

    pub fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let mut session = self.tabs.remove(idx);
        session.close();
        self.active_tab = next_active_after_close(self.tabs.len() + 1, idx, self.active_tab);
        self.end_capture();
        if self.tabs.is_empty() {
            self.show_home = true;
        }
    }

    pub fn begin_capture(&mut self) {
        self.captured = true;
    }

    pub fn end_capture(&mut self) {
        self.captured = false;
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::next_active_after_close;

    #[test]
    fn close_active_middle_selects_right_neighbor() {
        assert_eq!(next_active_after_close(3, 1, Some(1)), Some(1));
    }

    #[test]
    fn close_active_last_selects_left_neighbor() {
        assert_eq!(next_active_after_close(3, 2, Some(2)), Some(1));
    }

    #[test]
    fn close_before_active_shifts_index() {
        assert_eq!(next_active_after_close(3, 0, Some(2)), Some(1));
    }

    #[test]
    fn close_after_active_keeps_index() {
        assert_eq!(next_active_after_close(3, 2, Some(0)), Some(0));
    }

    #[test]
    fn close_only_tab_selects_none() {
        assert_eq!(next_active_after_close(1, 0, Some(0)), None);
    }
}
