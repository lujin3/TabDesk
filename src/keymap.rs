//! winit 物理键位 -> RDP PC/AT set-1 scancode 的映射（常用键子集）。
//!
//! RDP 期望 set-1 scancode；扩展键（方向键、Delete、右 Ctrl/Alt 等）带
//! extended 标志。修饰键不在这里处理：由 winit 的 `ModifiersChanged`
//! 统一转发（见 main.rs），避免左右修饰键状态不一致。

use ironrdp::input::Scancode;
use winit::keyboard::KeyCode;

/// 修饰键：状态由 `ModifiersChanged` 转发，`KeyboardInput` 里跳过。
pub fn is_modifier(key: KeyCode) -> bool {
    matches!(
        key,
        KeyCode::ShiftLeft
            | KeyCode::ShiftRight
            | KeyCode::ControlLeft
            | KeyCode::ControlRight
            | KeyCode::AltLeft
            | KeyCode::AltRight
            | KeyCode::SuperLeft
            | KeyCode::SuperRight
    )
}

pub fn map_key_code(key: KeyCode) -> Option<Scancode> {
    let (extended, code) = match key {
        KeyCode::Escape => (false, 0x01),
        KeyCode::Digit1 => (false, 0x02),
        KeyCode::Digit2 => (false, 0x03),
        KeyCode::Digit3 => (false, 0x04),
        KeyCode::Digit4 => (false, 0x05),
        KeyCode::Digit5 => (false, 0x06),
        KeyCode::Digit6 => (false, 0x07),
        KeyCode::Digit7 => (false, 0x08),
        KeyCode::Digit8 => (false, 0x09),
        KeyCode::Digit9 => (false, 0x0A),
        KeyCode::Digit0 => (false, 0x0B),
        KeyCode::Minus => (false, 0x0C),
        KeyCode::Equal => (false, 0x0D),
        KeyCode::Backspace => (false, 0x0E),
        KeyCode::Tab => (false, 0x0F),
        KeyCode::KeyQ => (false, 0x10),
        KeyCode::KeyW => (false, 0x11),
        KeyCode::KeyE => (false, 0x12),
        KeyCode::KeyR => (false, 0x13),
        KeyCode::KeyT => (false, 0x14),
        KeyCode::KeyY => (false, 0x15),
        KeyCode::KeyU => (false, 0x16),
        KeyCode::KeyI => (false, 0x17),
        KeyCode::KeyO => (false, 0x18),
        KeyCode::KeyP => (false, 0x19),
        KeyCode::BracketLeft => (false, 0x1A),
        KeyCode::BracketRight => (false, 0x1B),
        KeyCode::Enter => (false, 0x1C),
        KeyCode::KeyA => (false, 0x1E),
        KeyCode::KeyS => (false, 0x1F),
        KeyCode::KeyD => (false, 0x20),
        KeyCode::KeyF => (false, 0x21),
        KeyCode::KeyG => (false, 0x22),
        KeyCode::KeyH => (false, 0x23),
        KeyCode::KeyJ => (false, 0x24),
        KeyCode::KeyK => (false, 0x25),
        KeyCode::KeyL => (false, 0x26),
        KeyCode::Semicolon => (false, 0x27),
        KeyCode::Quote => (false, 0x28),
        KeyCode::Backquote => (false, 0x29),
        KeyCode::Backslash => (false, 0x2B),
        KeyCode::KeyZ => (false, 0x2C),
        KeyCode::KeyX => (false, 0x2D),
        KeyCode::KeyC => (false, 0x2E),
        KeyCode::KeyV => (false, 0x2F),
        KeyCode::KeyB => (false, 0x30),
        KeyCode::KeyN => (false, 0x31),
        KeyCode::KeyM => (false, 0x32),
        KeyCode::Comma => (false, 0x33),
        KeyCode::Period => (false, 0x34),
        KeyCode::Slash => (false, 0x35),
        KeyCode::Space => (false, 0x39),
        KeyCode::CapsLock => (false, 0x3A),
        KeyCode::F1 => (false, 0x3B),
        KeyCode::F2 => (false, 0x3C),
        KeyCode::F3 => (false, 0x3D),
        KeyCode::F4 => (false, 0x3E),
        KeyCode::F5 => (false, 0x3F),
        KeyCode::F6 => (false, 0x40),
        KeyCode::F7 => (false, 0x41),
        KeyCode::F8 => (false, 0x42),
        KeyCode::F9 => (false, 0x43),
        KeyCode::F10 => (false, 0x44),
        KeyCode::F11 => (false, 0x57),
        KeyCode::F12 => (false, 0x58),
        // 小键盘
        KeyCode::Numpad7 => (false, 0x47),
        KeyCode::Numpad8 => (false, 0x48),
        KeyCode::Numpad9 => (false, 0x49),
        KeyCode::NumpadSubtract => (false, 0x4A),
        KeyCode::Numpad4 => (false, 0x4B),
        KeyCode::Numpad5 => (false, 0x4C),
        KeyCode::Numpad6 => (false, 0x4D),
        KeyCode::NumpadAdd => (false, 0x4E),
        KeyCode::Numpad1 => (false, 0x4F),
        KeyCode::Numpad2 => (false, 0x50),
        KeyCode::Numpad3 => (false, 0x51),
        KeyCode::Numpad0 => (false, 0x52),
        KeyCode::NumpadDecimal => (false, 0x53),
        KeyCode::NumpadMultiply => (false, 0x37),
        KeyCode::NumpadDivide => (true, 0x35),
        KeyCode::NumpadEnter => (true, 0x1C),
        // 扩展键
        KeyCode::Home => (true, 0x47),
        KeyCode::ArrowUp => (true, 0x48),
        KeyCode::PageUp => (true, 0x49),
        KeyCode::ArrowLeft => (true, 0x4B),
        KeyCode::ArrowRight => (true, 0x4D),
        KeyCode::End => (true, 0x4F),
        KeyCode::ArrowDown => (true, 0x50),
        KeyCode::PageDown => (true, 0x51),
        KeyCode::Insert => (true, 0x52),
        KeyCode::Delete => (true, 0x53),
        _ => return None,
    };
    Some(Scancode::from_u8(extended, code))
}

/// Ctrl+Alt+Del 用的 scancode（左 Ctrl、左 Alt、扩展 Delete）。
pub const CTRL_LEFT: Scancode = Scancode::from_u8(false, 0x1D);
pub const ALT_LEFT: Scancode = Scancode::from_u8(false, 0x38);
pub const DELETE: Scancode = Scancode::from_u8(true, 0x53);
pub const SHIFT_LEFT: Scancode = Scancode::from_u8(false, 0x2A);
pub const SUPER_LEFT: Scancode = Scancode::from_u8(true, 0x5B);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_keys_map_to_set1_scancodes() {
        assert_eq!(map_key_code(KeyCode::KeyA).unwrap().as_u8(), (false, 0x1E));
        assert_eq!(map_key_code(KeyCode::Enter).unwrap().as_u8(), (false, 0x1C));
        assert_eq!(
            map_key_code(KeyCode::Escape).unwrap().as_u8(),
            (false, 0x01)
        );
        assert_eq!(map_key_code(KeyCode::F5).unwrap().as_u8(), (false, 0x3F));
        assert_eq!(
            map_key_code(KeyCode::Digit0).unwrap().as_u8(),
            (false, 0x0B)
        );
    }

    #[test]
    fn extended_keys_carry_extended_flag() {
        assert_eq!(
            map_key_code(KeyCode::ArrowUp).unwrap().as_u8(),
            (true, 0x48)
        );
        assert_eq!(map_key_code(KeyCode::Delete).unwrap().as_u8(), (true, 0x53));
    }

    #[test]
    fn modifiers_are_not_mapped_here() {
        assert!(is_modifier(KeyCode::ControlLeft));
        assert!(map_key_code(KeyCode::ControlLeft).is_none());
        assert!(!is_modifier(KeyCode::KeyA));
    }
}
