//! Slint `KeyEvent.text` -> RDP PC/AT set-1 scancode 的映射。
//!
//! Slint 拿到的是逻辑键（文本/特殊键码），不是物理键位：字母按字符
//! 映射（QWERTY 布局假设，非 QWERTY 布局下远程端看到的是字符对应
//! 的美式键位），小键盘与主键盘区同名键无法区分（数字/Enter 等按
//! 主键盘区发）。特殊键的码点见 slint 的 `platform::Key`。
//! 修饰键左右可区分（Shift/ShiftR、Control/ControlR、Alt/AltGr、
//! Meta/MetaR），由 main.rs 按事件同步状态，这里只给 scancode。

use ironrdp::input::Scancode;
use slint::platform::Key;

/// 修饰键的 scancode（左/右分开，AltGr 按右 Alt 发）。
pub fn modifier_scancode(text: &str) -> Option<Scancode> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match c {
        x if x == char::from(Key::Shift) => SHIFT_LEFT,
        x if x == char::from(Key::ShiftR) => SHIFT_RIGHT,
        x if x == char::from(Key::Control) => CTRL_LEFT,
        x if x == char::from(Key::ControlR) => CTRL_RIGHT,
        x if x == char::from(Key::Alt) => ALT_LEFT,
        x if x == char::from(Key::AltGr) => ALT_RIGHT,
        x if x == char::from(Key::Meta) => SUPER_LEFT,
        x if x == char::from(Key::MetaR) => SUPER_RIGHT,
        _ => return None,
    })
}

pub fn is_modifier(text: &str) -> bool {
    modifier_scancode(text).is_some()
}

/// 是否某个特殊键（快捷键判断用，如 Escape / F11 / Return / End）。
pub fn is_key(text: &str, key: Key) -> bool {
    let mut chars = text.chars();
    chars.next() == Some(char::from(key)) && chars.next().is_none()
}

/// 普通键映射。`text` 是 KeyEvent 的文本：单字符（字母/数字/符号/
/// 控制字符）或特殊键码点。多字符文本（IME 提交等）返回 None，
/// 不逐字发 scancode，避免和远程端输入法打架。
pub fn map_key_text(text: &str) -> Option<Scancode> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    let (extended, code) = match c {
        // 特殊键（码点与 slint::platform::Key 一致）
        x if x == char::from(Key::Escape) => (false, 0x01),
        x if x == char::from(Key::Backspace) => (false, 0x0E),
        x if x == char::from(Key::Tab) => (false, 0x0F),
        x if x == char::from(Key::Return) => (false, 0x1C),
        x if x == char::from(Key::Delete) => (true, 0x53),
        x if x == char::from(Key::CapsLock) => (false, 0x3A),
        x if x == char::from(Key::UpArrow) => (true, 0x48),
        x if x == char::from(Key::DownArrow) => (true, 0x50),
        x if x == char::from(Key::LeftArrow) => (true, 0x4B),
        x if x == char::from(Key::RightArrow) => (true, 0x4D),
        x if x == char::from(Key::Home) => (true, 0x47),
        x if x == char::from(Key::End) => (true, 0x4F),
        x if x == char::from(Key::PageUp) => (true, 0x49),
        x if x == char::from(Key::PageDown) => (true, 0x51),
        x if x == char::from(Key::Insert) => (true, 0x52),
        x if x == char::from(Key::F1) => (false, 0x3B),
        x if x == char::from(Key::F2) => (false, 0x3C),
        x if x == char::from(Key::F3) => (false, 0x3D),
        x if x == char::from(Key::F4) => (false, 0x3E),
        x if x == char::from(Key::F5) => (false, 0x3F),
        x if x == char::from(Key::F6) => (false, 0x40),
        x if x == char::from(Key::F7) => (false, 0x41),
        x if x == char::from(Key::F8) => (false, 0x42),
        x if x == char::from(Key::F9) => (false, 0x43),
        x if x == char::from(Key::F10) => (false, 0x44),
        x if x == char::from(Key::F11) => (false, 0x57),
        x if x == char::from(Key::F12) => (false, 0x58),
        x if x == char::from(Key::ScrollLock) => (false, 0x46),
        x if x == char::from(Key::Pause) => (false, 0x45),
        x if x == char::from(Key::SysReq) => (true, 0x37),
        x if x == char::from(Key::Menu) => (true, 0x5D),
        // 修饰键码点落在控制字符区间内，先排除（走 modifier_scancode）。
        x if modifier_scancode(&x.to_string()).is_some() => return None,
        // Ctrl+字母在部分平台上以控制字符到达（Ctrl+A = \u{1}），
        // 退回字母键；Tab/Return/Escape/Backspace 已在上面命中。
        '\u{1}'..='\u{1a}' => return letter_scancode((b'a' + (c as u8 - 1)) as char),
        // 字母（大小写同键，Shift 状态单独转发）
        'a'..='z' | 'A'..='Z' => return letter_scancode(c.to_ascii_lowercase()),
        // 数字与 Shift 符号同键
        '1' | '!' => (false, 0x02),
        '2' | '@' => (false, 0x03),
        '3' | '#' => (false, 0x04),
        '4' | '$' => (false, 0x05),
        '5' | '%' => (false, 0x06),
        '6' | '^' => (false, 0x07),
        '7' | '&' => (false, 0x08),
        '8' | '*' => (false, 0x09),
        '9' | '(' => (false, 0x0A),
        '0' | ')' => (false, 0x0B),
        '-' | '_' => (false, 0x0C),
        '=' | '+' => (false, 0x0D),
        '[' | '{' => (false, 0x1A),
        ']' | '}' => (false, 0x1B),
        ';' | ':' => (false, 0x27),
        '\'' | '"' => (false, 0x28),
        '`' | '~' => (false, 0x29),
        '\\' | '|' => (false, 0x2B),
        ',' | '<' => (false, 0x33),
        '.' | '>' => (false, 0x34),
        '/' | '?' => (false, 0x35),
        ' ' => (false, 0x39),
        _ => return None,
    };
    Some(Scancode::from_u8(extended, code))
}

fn letter_scancode(c: char) -> Option<Scancode> {
    let code = match c {
        'q' => 0x10,
        'w' => 0x11,
        'e' => 0x12,
        'r' => 0x13,
        't' => 0x14,
        'y' => 0x15,
        'u' => 0x16,
        'i' => 0x17,
        'o' => 0x18,
        'p' => 0x19,
        'a' => 0x1E,
        's' => 0x1F,
        'd' => 0x20,
        'f' => 0x21,
        'g' => 0x22,
        'h' => 0x23,
        'j' => 0x24,
        'k' => 0x25,
        'l' => 0x26,
        'z' => 0x2C,
        'x' => 0x2D,
        'c' => 0x2E,
        'v' => 0x2F,
        'b' => 0x30,
        'n' => 0x31,
        'm' => 0x32,
        _ => return None,
    };
    Some(Scancode::from_u8(false, code))
}

/// Ctrl+Alt+Del 用的 scancode（左 Ctrl、左 Alt、扩展 Delete）。
pub const CTRL_LEFT: Scancode = Scancode::from_u8(false, 0x1D);
pub const CTRL_RIGHT: Scancode = Scancode::from_u8(true, 0x1D);
pub const ALT_LEFT: Scancode = Scancode::from_u8(false, 0x38);
pub const ALT_RIGHT: Scancode = Scancode::from_u8(true, 0x38);
pub const DELETE: Scancode = Scancode::from_u8(true, 0x53);
pub const SHIFT_LEFT: Scancode = Scancode::from_u8(false, 0x2A);
pub const SHIFT_RIGHT: Scancode = Scancode::from_u8(false, 0x36);
pub const SUPER_LEFT: Scancode = Scancode::from_u8(true, 0x5B);
pub const SUPER_RIGHT: Scancode = Scancode::from_u8(true, 0x5C);

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(key: Key) -> String {
        char::from(key).to_string()
    }

    #[test]
    fn common_keys_map_to_set1_scancodes() {
        assert_eq!(map_key_text("a").unwrap().as_u8(), (false, 0x1E));
        assert_eq!(map_key_text("A").unwrap().as_u8(), (false, 0x1E));
        assert_eq!(
            map_key_text(&text_of(Key::Return)).unwrap().as_u8(),
            (false, 0x1C)
        );
        assert_eq!(
            map_key_text(&text_of(Key::Escape)).unwrap().as_u8(),
            (false, 0x01)
        );
        assert_eq!(
            map_key_text(&text_of(Key::F5)).unwrap().as_u8(),
            (false, 0x3F)
        );
        assert_eq!(map_key_text("0").unwrap().as_u8(), (false, 0x0B));
        assert_eq!(map_key_text(" ").unwrap().as_u8(), (false, 0x39));
    }

    #[test]
    fn shifted_symbols_map_to_base_key() {
        assert_eq!(map_key_text("!").unwrap().as_u8(), (false, 0x02));
        assert_eq!(map_key_text("?").unwrap().as_u8(), (false, 0x35));
        assert_eq!(map_key_text("{").unwrap().as_u8(), (false, 0x1A));
    }

    #[test]
    fn ctrl_letter_control_chars_map_back_to_letter() {
        // Ctrl+C = \u{3}
        assert_eq!(map_key_text("\u{3}").unwrap().as_u8(), (false, 0x2E));
    }

    #[test]
    fn extended_keys_carry_extended_flag() {
        assert_eq!(
            map_key_text(&text_of(Key::UpArrow)).unwrap().as_u8(),
            (true, 0x48)
        );
        assert_eq!(
            map_key_text(&text_of(Key::Delete)).unwrap().as_u8(),
            (true, 0x53)
        );
        assert_eq!(
            map_key_text(&text_of(Key::End)).unwrap().as_u8(),
            (true, 0x4F)
        );
    }

    #[test]
    fn modifiers_are_not_mapped_as_normal_keys() {
        assert!(is_modifier(&text_of(Key::Control)));
        assert!(is_modifier(&text_of(Key::ShiftR)));
        assert!(map_key_text(&text_of(Key::Control)).is_none());
        assert!(!is_modifier("a"));
        assert_eq!(
            modifier_scancode(&text_of(Key::ControlR)).unwrap().as_u8(),
            (true, 0x1D)
        );
    }

    #[test]
    fn local_shortcuts_are_not_forwarded() {
        let ret = text_of(Key::Return);
        // Ctrl+Alt+Enter 捕获/未捕获都切全屏
        assert_eq!(
            classify_key(true, false, false, true, &ret, true, true, false),
            KeyAction::ToggleFullscreen
        );
        assert_eq!(
            classify_key(false, false, false, true, &ret, true, true, false),
            KeyAction::ToggleFullscreen
        );
        // 未捕获 F11 切全屏；捕获时 F11 是远程键
        let f11 = text_of(Key::F11);
        assert_eq!(
            classify_key(false, false, false, true, &f11, false, false, false),
            KeyAction::ToggleFullscreen
        );
        assert_eq!(
            classify_key(true, false, false, true, &f11, false, false, false),
            KeyAction::Forward
        );
        // 捕获时 Ctrl+Alt+End 发 Ctrl+Alt+Del
        let end = text_of(Key::End);
        assert_eq!(
            classify_key(true, false, false, true, &end, true, true, false),
            KeyAction::SendCtrlAltDel
        );
    }

    #[test]
    fn escape_layers_and_remote_combos() {
        let esc = text_of(Key::Escape);
        // 捕获时裸 Esc 退捕获
        assert_eq!(
            classify_key(true, true, false, true, &esc, false, false, false),
            KeyAction::ExitCapture
        );
        // Ctrl+Shift+Esc 是远程快捷键，必须转发
        assert_eq!(
            classify_key(true, false, false, true, &esc, true, false, true),
            KeyAction::Forward
        );
        // 未捕获：弹窗优先于退全屏
        assert_eq!(
            classify_key(false, true, true, true, &esc, false, false, false),
            KeyAction::CloseDialog
        );
        assert_eq!(
            classify_key(false, true, false, true, &esc, false, false, false),
            KeyAction::ExitFullscreen
        );
        assert_eq!(
            classify_key(false, false, false, true, &esc, false, false, false),
            KeyAction::Local
        );
    }

    #[test]
    fn remote_combos_forward() {
        // Ctrl+C / Alt+Tab / Win 键在捕获时都转发
        assert_eq!(
            classify_key(true, false, false, true, "c", true, false, false),
            KeyAction::Forward
        );
        assert_eq!(
            classify_key(
                true,
                false,
                false,
                true,
                &text_of(Key::Tab),
                false,
                true,
                false
            ),
            KeyAction::Forward
        );
        assert_eq!(
            classify_key(
                true,
                false,
                false,
                true,
                &text_of(Key::Meta),
                false,
                false,
                false
            ),
            KeyAction::Forward
        );
    }

    #[test]
    fn modifier_tracker_pairs_press_and_release() {
        let mut tracker = ModifierTracker::default();
        let ctrl = text_of(Key::Control);
        assert_eq!(tracker.on_modifier(&ctrl, true), Some((CTRL_LEFT, true)));
        // 重复按下不重发
        assert_eq!(tracker.on_modifier(&ctrl, true), None);
        // 已按着时 ensure 不补发
        assert!(tracker.ensure_pressed(false, true, false, false).is_empty());
        assert_eq!(tracker.on_modifier(&ctrl, false), Some((CTRL_LEFT, false)));
        // 没按过就释放不发
        assert_eq!(tracker.on_modifier(&ctrl, false), None);
    }

    #[test]
    fn modifier_tracker_synthesizes_missing_press() {
        let mut tracker = ModifierTracker::default();
        // 没收到 Ctrl 按下事件，但普通键 modifiers 显示 Ctrl 按着
        let ops = tracker.ensure_pressed(false, true, false, false);
        assert_eq!(ops, vec![(CTRL_LEFT, true)]);
        // modifiers 还按着时不释放合成键
        assert!(
            tracker
                .release_synthetic(false, true, false, false)
                .is_empty()
        );
        // 松开后补发释放，成对
        let ops = tracker.release_synthetic(false, false, false, false);
        assert_eq!(ops, vec![(CTRL_LEFT, false)]);
    }

    #[test]
    fn multi_char_text_is_not_mapped() {
        assert!(map_key_text("中文").is_none());
        assert!(map_key_text("").is_none());
    }
}

/// 快捷键判定结果（纯逻辑，main.rs 按此执行）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    /// 本地切全屏（Ctrl+Alt+Enter 任意状态 / 未捕获 F11），不发远程。
    ToggleFullscreen,
    /// 未捕获且全屏时 Esc 退全屏。
    ExitFullscreen,
    /// 未捕获且有弹窗时 Esc 关弹窗。
    CloseDialog,
    /// 捕获时裸 Esc 退捕获（不发远程）。
    ExitCapture,
    /// 捕获时 Ctrl+Alt+End：给远程发 Ctrl+Alt+Del。
    SendCtrlAltDel,
    /// 转发给远程端（捕获状态的普通键与组合键）。
    Forward,
    /// 交给本地界面（未捕获的普通键）。
    Local,
}

/// 判定一个按键的去向。组合键要点：捕获时带修饰键的 Esc
/// （Ctrl+Shift+Esc 等）是远程快捷键，必须转发，不能退捕获；
/// 只有裸 Esc 才退捕获。
pub fn classify_key(
    captured: bool,
    fullscreen: bool,
    dialog_open: bool,
    pressed: bool,
    text: &str,
    control: bool,
    alt: bool,
    shift: bool,
) -> KeyAction {
    if pressed && control && alt && is_key(text, Key::Return) {
        return KeyAction::ToggleFullscreen;
    }
    if !captured {
        if pressed && is_key(text, Key::F11) {
            return KeyAction::ToggleFullscreen;
        }
        if pressed && is_key(text, Key::Escape) {
            if dialog_open {
                return KeyAction::CloseDialog;
            }
            if fullscreen {
                return KeyAction::ExitFullscreen;
            }
        }
        return KeyAction::Local;
    }
    if pressed && is_key(text, Key::Escape) && !control && !alt && !shift {
        return KeyAction::ExitCapture;
    }
    if pressed && control && alt && is_key(text, Key::End) {
        return KeyAction::SendCtrlAltDel;
    }
    KeyAction::Forward
}

/// 修饰键按下状态跟踪，保证发给远程端的修饰键按下/释放成对：
/// 修饰键自身的事件按左右区分转发；普通键事件若 modifiers 显示
/// 某修饰键按着但没收到过它的按下事件（捕获中途按下/焦点切换），
/// 补发左键按下（记为合成），其释放事件或 modifiers 变空时补释放。
#[derive(Debug, Default)]
pub struct ModifierTracker {
    /// 已发给远程端且未释放的修饰键 scancode（extended<<8 | code）。
    pressed: std::collections::HashSet<u16>,
    /// 合成补发的修饰键（没有真实按下事件对应）。
    synthetic: std::collections::HashSet<u16>,
}

fn scan_key(scancode: Scancode) -> u16 {
    let (extended, code) = scancode.as_u8();
    ((extended as u16) << 8) | code as u16
}

impl ModifierTracker {
    /// 修饰键自身事件：返回要发的操作（重复按下不重发）。
    pub fn on_modifier(&mut self, text: &str, pressed: bool) -> Option<(Scancode, bool)> {
        let scancode = modifier_scancode(text)?;
        let key = scan_key(scancode);
        if pressed {
            if self.pressed.insert(key) {
                self.synthetic.remove(&key);
                return Some((scancode, true));
            }
            None
        } else if self.pressed.remove(&key) {
            self.synthetic.remove(&key);
            Some((scancode, false))
        } else {
            None
        }
    }

    /// 普通键按下前：modifiers 里按着但未发过按下的修饰键补发。
    pub fn ensure_pressed(
        &mut self,
        shift: bool,
        control: bool,
        alt: bool,
        meta: bool,
    ) -> Vec<(Scancode, bool)> {
        let mut ops = Vec::new();
        for (down, scancode, right) in [
            (shift, SHIFT_LEFT, Scancode::from_u8(false, 0x36)),
            (control, CTRL_LEFT, Scancode::from_u8(true, 0x1D)),
            (alt, ALT_LEFT, Scancode::from_u8(true, 0x38)),
            (meta, SUPER_LEFT, Scancode::from_u8(true, 0x5C)),
        ] {
            if down
                && !self.pressed.contains(&scan_key(scancode))
                && !self.pressed.contains(&scan_key(right))
            {
                self.pressed.insert(scan_key(scancode));
                self.synthetic.insert(scan_key(scancode));
                ops.push((scancode, true));
            }
        }
        ops
    }

    /// 普通键释放后：合成修饰键若 modifiers 已显示松开，补发释放。
    pub fn release_synthetic(
        &mut self,
        shift: bool,
        control: bool,
        alt: bool,
        meta: bool,
    ) -> Vec<(Scancode, bool)> {
        let mut ops = Vec::new();
        for (down, scancode) in [
            (shift, SHIFT_LEFT),
            (control, CTRL_LEFT),
            (alt, ALT_LEFT),
            (meta, SUPER_LEFT),
        ] {
            let key = scan_key(scancode);
            if !down && self.synthetic.remove(&key) && self.pressed.remove(&key) {
                ops.push((scancode, false));
            }
        }
        ops
    }

    pub fn clear(&mut self) {
        self.pressed.clear();
        self.synthetic.clear();
    }
}

/// winit 物理键 -> RDP set-1 scancode，与 ironrdp-viewer 的
/// map_key_code 同路：按物理键位转发，不依赖逻辑布局/输入法，
/// Alt+Tab、Win 键等系统组合也能原样到达远程。
pub fn map_key_code(code: winit::keyboard::KeyCode) -> Option<Scancode> {
    use winit::keyboard::KeyCode::*;
    let (extended, code) = match code {
        Escape => (false, 0x01),
        Digit1 => (false, 0x02),
        Digit2 => (false, 0x03),
        Digit3 => (false, 0x04),
        Digit4 => (false, 0x05),
        Digit5 => (false, 0x06),
        Digit6 => (false, 0x07),
        Digit7 => (false, 0x08),
        Digit8 => (false, 0x09),
        Digit9 => (false, 0x0A),
        Digit0 => (false, 0x0B),
        Minus => (false, 0x0C),
        Equal => (false, 0x0D),
        Backspace => (false, 0x0E),
        Tab => (false, 0x0F),
        KeyQ => (false, 0x10),
        KeyW => (false, 0x11),
        KeyE => (false, 0x12),
        KeyR => (false, 0x13),
        KeyT => (false, 0x14),
        KeyY => (false, 0x15),
        KeyU => (false, 0x16),
        KeyI => (false, 0x17),
        KeyO => (false, 0x18),
        KeyP => (false, 0x19),
        BracketLeft => (false, 0x1A),
        BracketRight => (false, 0x1B),
        Enter => (false, 0x1C),
        ControlLeft => (false, 0x1D),
        KeyA => (false, 0x1E),
        KeyS => (false, 0x1F),
        KeyD => (false, 0x20),
        KeyF => (false, 0x21),
        KeyG => (false, 0x22),
        KeyH => (false, 0x23),
        KeyJ => (false, 0x24),
        KeyK => (false, 0x25),
        KeyL => (false, 0x26),
        Semicolon => (false, 0x27),
        Quote => (false, 0x28),
        Backquote => (false, 0x29),
        ShiftLeft => (false, 0x2A),
        Backslash => (false, 0x2B),
        KeyZ => (false, 0x2C),
        KeyX => (false, 0x2D),
        KeyC => (false, 0x2E),
        KeyV => (false, 0x2F),
        KeyB => (false, 0x30),
        KeyN => (false, 0x31),
        KeyM => (false, 0x32),
        Comma => (false, 0x33),
        Period => (false, 0x34),
        Slash => (false, 0x35),
        ShiftRight => (false, 0x36),
        NumpadMultiply => (false, 0x37),
        AltLeft => (false, 0x38),
        Space => (false, 0x39),
        CapsLock => (false, 0x3A),
        F1 => (false, 0x3B),
        F2 => (false, 0x3C),
        F3 => (false, 0x3D),
        F4 => (false, 0x3E),
        F5 => (false, 0x3F),
        F6 => (false, 0x40),
        F7 => (false, 0x41),
        F8 => (false, 0x42),
        F9 => (false, 0x43),
        F10 => (false, 0x44),
        NumLock => (true, 0x45),
        ScrollLock => (false, 0x46),
        Numpad7 => (false, 0x47),
        Numpad8 => (false, 0x48),
        Numpad9 => (false, 0x49),
        NumpadSubtract => (false, 0x4A),
        Numpad4 => (false, 0x4B),
        Numpad5 => (false, 0x4C),
        Numpad6 => (false, 0x4D),
        NumpadAdd => (false, 0x4E),
        Numpad1 => (false, 0x4F),
        Numpad2 => (false, 0x50),
        Numpad3 => (false, 0x51),
        Numpad0 => (false, 0x52),
        NumpadDecimal => (false, 0x53),
        F11 => (false, 0x57),
        F12 => (false, 0x58),
        F13 => (false, 0x64),
        F14 => (false, 0x65),
        F15 => (false, 0x66),
        IntlBackslash => (false, 0x56),
        NumpadEnter => (true, 0x1C),
        ControlRight => (true, 0x1D),
        NumpadDivide => (true, 0x35),
        PrintScreen => (true, 0x37),
        AltRight => (true, 0x38),
        Home => (true, 0x47),
        ArrowUp => (true, 0x48),
        PageUp => (true, 0x49),
        ArrowLeft => (true, 0x4B),
        ArrowRight => (true, 0x4D),
        End => (true, 0x4F),
        ArrowDown => (true, 0x50),
        PageDown => (true, 0x51),
        Insert => (true, 0x52),
        Delete => (true, 0x53),
        SuperLeft => (true, 0x5B),
        SuperRight => (true, 0x5C),
        ContextMenu => (true, 0x5D),
        Pause => (true, 0x45),
        _ => return None,
    };
    Some(Scancode::from_u8(extended, code))
}

#[test]
fn physical_key_codes_map_to_set1_scancodes() {
    use winit::keyboard::KeyCode;
    assert_eq!(map_key_code(KeyCode::Tab).unwrap().as_u8(), (false, 0x0F));
    assert_eq!(
        map_key_code(KeyCode::AltLeft).unwrap().as_u8(),
        (false, 0x38)
    );
    assert_eq!(
        map_key_code(KeyCode::SuperLeft).unwrap().as_u8(),
        (true, 0x5B)
    );
    assert_eq!(
        map_key_code(KeyCode::NumpadEnter).unwrap().as_u8(),
        (true, 0x1C)
    );
}
