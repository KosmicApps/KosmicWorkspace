//! Input for a [`WebView`](crate::WebView): plain-data events the widget publishes,
//! and their conversion to CEF's key codes and modifier flags.

use cosmic::iced::keyboard::{self, Key, Modifiers, key::Code, key::Named, key::Physical};
use std::ops::Range;

/// CEF `cef_event_flags_t` bits.
pub mod flags {
    pub const CAPS_LOCK: u32 = 1 << 0;
    pub const SHIFT: u32 = 1 << 1;
    pub const CONTROL: u32 = 1 << 2;
    pub const ALT: u32 = 1 << 3;
    pub const LEFT_MOUSE: u32 = 1 << 4;
    pub const MIDDLE_MOUSE: u32 = 1 << 5;
    pub const RIGHT_MOUSE: u32 = 1 << 6;
    pub const COMMAND: u32 = 1 << 7;
    pub const IS_KEY_PAD: u32 = 1 << 9;
    pub const IS_REPEAT: u32 = 1 << 13;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

impl MouseButton {
    pub fn flag(self) -> u32 {
        match self {
            Self::Left => flags::LEFT_MOUSE,
            Self::Middle => flags::MIDDLE_MOUSE,
            Self::Right => flags::RIGHT_MOUSE,
            Self::Back | Self::Forward => 0,
        }
    }
}

/// Coordinates are in logical pixels relative to the view's top-left corner.
#[derive(Debug, Clone, PartialEq)]
pub enum InputEvent {
    /// The widget's size changed (logical pixels).
    Resized { width: u32, height: u32 },
    Focus(bool),
    MouseMove { x: i32, y: i32, modifiers: u32 },
    MouseLeave { modifiers: u32 },
    MouseButton { button: MouseButton, pressed: bool, x: i32, y: i32, click_count: i32, modifiers: u32 },
    /// Deltas in pixels; positive `dy` scrolls up, as in CEF.
    Wheel { dx: i32, dy: i32, x: i32, y: i32, modifiers: u32 },
    Key(KeyInput),
    /// IME composition in progress. `cursor` is a byte range in `text`.
    ImePreedit { text: String, cursor: Option<Range<usize>> },
    ImeCommit(String),
    /// A paste key press, with what the system clipboard held at that moment.
    Paste { key: KeyInput, data: crate::ClipboardData },
}

#[derive(Debug, Clone, PartialEq)]
pub struct KeyInput {
    pub pressed: bool,
    /// Chromium `VKEY_*` (Windows virtual-key) code.
    pub windows_key_code: i32,
    /// XKB keycode (evdev + 8), which Chromium maps to `KeyboardEvent.code`.
    pub native_key_code: i32,
    /// Text typed by this key press, sent as CHAR events.
    pub text: Option<String>,
    pub modifiers: u32,
}

pub fn modifier_flags(m: Modifiers) -> u32 {
    let mut f = 0;
    if m.shift() {
        f |= flags::SHIFT;
    }
    if m.control() {
        f |= flags::CONTROL;
    }
    if m.alt() {
        f |= flags::ALT;
    }
    if m.logo() {
        f |= flags::COMMAND;
    }
    f
}

/// Converts an iced key event. `buttons` are the mouse-button flags currently held.
pub fn key_input(event: &keyboard::Event, buttons: u32) -> Option<KeyInput> {
    let (pressed, key, physical, modifiers, text, repeat) = match event {
        keyboard::Event::KeyPressed { key, physical_key, modifiers, text, repeat, .. } => {
            (true, key, physical_key, *modifiers, text.as_ref().map(|t| t.to_string()), *repeat)
        }
        keyboard::Event::KeyReleased { key, physical_key, modifiers, .. } => {
            (false, key, physical_key, *modifiers, None, false)
        }
        keyboard::Event::ModifiersChanged(_) => return None,
    };
    let code = match physical {
        Physical::Code(c) => Some(*c),
        Physical::Unidentified(_) => None,
    };
    let windows_key_code = vkey(key, code)?;
    let mut modifiers = modifier_flags(modifiers) | buttons;
    if repeat {
        modifiers |= flags::IS_REPEAT;
    }
    if code.is_some_and(is_keypad) {
        modifiers |= flags::IS_KEY_PAD;
    }
    // Control characters (backspace, escape, delete…) are handled from the key-down;
    // Enter and Tab still need their CHAR events to insert text.
    let text = text.filter(|t| {
        !t.is_empty() && t.chars().all(|c| !c.is_control() || c == '\r' || c == '\t')
    });
    Some(KeyInput {
        pressed,
        windows_key_code,
        native_key_code: code.and_then(evdev).map_or(0, |e| e + 8),
        text,
        modifiers,
    })
}

fn is_keypad(c: Code) -> bool {
    matches!(
        c,
        Code::Numpad0
            | Code::Numpad1
            | Code::Numpad2
            | Code::Numpad3
            | Code::Numpad4
            | Code::Numpad5
            | Code::Numpad6
            | Code::Numpad7
            | Code::Numpad8
            | Code::Numpad9
            | Code::NumpadAdd
            | Code::NumpadSubtract
            | Code::NumpadMultiply
            | Code::NumpadDivide
            | Code::NumpadDecimal
            | Code::NumpadEnter
    )
}

/// Windows virtual-key code. Letters and digits follow the layout (so Ctrl+Z is Z
/// wherever the layout puts it); everything else follows the physical key.
fn vkey(key: &Key, code: Option<Code>) -> Option<i32> {
    if let Key::Character(s) = key {
        let mut chars = s.chars();
        if let (Some(c), None) = (chars.next(), chars.next())
            && c.is_ascii_alphanumeric()
        {
            return Some(c.to_ascii_uppercase() as i32);
        }
    }
    if let Key::Named(named) = key {
        let vk = match named {
            Named::Enter => 0x0D,
            Named::Tab => 0x09,
            Named::Backspace => 0x08,
            Named::Escape => 0x1B,
            Named::Delete => 0x2E,
            Named::Insert => 0x2D,
            Named::Home => 0x24,
            Named::End => 0x23,
            Named::PageUp => 0x21,
            Named::PageDown => 0x22,
            Named::ArrowLeft => 0x25,
            Named::ArrowUp => 0x26,
            Named::ArrowRight => 0x27,
            Named::ArrowDown => 0x28,
            Named::Shift => 0x10,
            Named::Control => 0x11,
            Named::Alt | Named::AltGraph => 0x12,
            Named::Super | Named::Meta => 0x5B,
            Named::CapsLock => 0x14,
            Named::NumLock => 0x90,
            Named::ScrollLock => 0x91,
            Named::ContextMenu => 0x5D,
            Named::PrintScreen => 0x2C,
            Named::Pause => 0x13,
            Named::F1 => 0x70,
            Named::F2 => 0x71,
            Named::F3 => 0x72,
            Named::F4 => 0x73,
            Named::F5 => 0x74,
            Named::F6 => 0x75,
            Named::F7 => 0x76,
            Named::F8 => 0x77,
            Named::F9 => 0x78,
            Named::F10 => 0x79,
            Named::F11 => 0x7A,
            Named::F12 => 0x7B,
            _ => 0,
        };
        if vk != 0 {
            return Some(vk);
        }
    }
    let vk = match code? {
        c @ (Code::KeyA
        | Code::KeyB
        | Code::KeyC
        | Code::KeyD
        | Code::KeyE
        | Code::KeyF
        | Code::KeyG
        | Code::KeyH
        | Code::KeyI
        | Code::KeyJ
        | Code::KeyK
        | Code::KeyL
        | Code::KeyM
        | Code::KeyN
        | Code::KeyO
        | Code::KeyP
        | Code::KeyQ
        | Code::KeyR
        | Code::KeyS
        | Code::KeyT
        | Code::KeyU
        | Code::KeyV
        | Code::KeyW
        | Code::KeyX
        | Code::KeyY
        | Code::KeyZ) => {
            let name = format!("{c:?}");
            name.as_bytes()[3] as i32
        }
        Code::Space => 0x20,
        Code::Digit0 => 0x30,
        Code::Digit1 => 0x31,
        Code::Digit2 => 0x32,
        Code::Digit3 => 0x33,
        Code::Digit4 => 0x34,
        Code::Digit5 => 0x35,
        Code::Digit6 => 0x36,
        Code::Digit7 => 0x37,
        Code::Digit8 => 0x38,
        Code::Digit9 => 0x39,
        Code::Numpad0 => 0x60,
        Code::Numpad1 => 0x61,
        Code::Numpad2 => 0x62,
        Code::Numpad3 => 0x63,
        Code::Numpad4 => 0x64,
        Code::Numpad5 => 0x65,
        Code::Numpad6 => 0x66,
        Code::Numpad7 => 0x67,
        Code::Numpad8 => 0x68,
        Code::Numpad9 => 0x69,
        Code::NumpadMultiply => 0x6A,
        Code::NumpadAdd => 0x6B,
        Code::NumpadSubtract => 0x6D,
        Code::NumpadDecimal => 0x6E,
        Code::NumpadDivide => 0x6F,
        Code::NumpadEnter => 0x0D,
        Code::Semicolon => 0xBA,
        Code::Equal => 0xBB,
        Code::Comma => 0xBC,
        Code::Minus => 0xBD,
        Code::Period => 0xBE,
        Code::Slash => 0xBF,
        Code::Backquote => 0xC0,
        Code::BracketLeft => 0xDB,
        Code::Backslash => 0xDC,
        Code::BracketRight => 0xDD,
        Code::Quote => 0xDE,
        Code::IntlBackslash => 0xE2,
        _ => return None,
    };
    Some(vk)
}

/// Linux evdev scan code for a physical key.
fn evdev(code: Code) -> Option<i32> {
    use Code::*;
    Some(match code {
        Escape => 1,
        Digit1 => 2,
        Digit2 => 3,
        Digit3 => 4,
        Digit4 => 5,
        Digit5 => 6,
        Digit6 => 7,
        Digit7 => 8,
        Digit8 => 9,
        Digit9 => 10,
        Digit0 => 11,
        Minus => 12,
        Equal => 13,
        Backspace => 14,
        Tab => 15,
        KeyQ => 16,
        KeyW => 17,
        KeyE => 18,
        KeyR => 19,
        KeyT => 20,
        KeyY => 21,
        KeyU => 22,
        KeyI => 23,
        KeyO => 24,
        KeyP => 25,
        BracketLeft => 26,
        BracketRight => 27,
        Enter => 28,
        ControlLeft => 29,
        KeyA => 30,
        KeyS => 31,
        KeyD => 32,
        KeyF => 33,
        KeyG => 34,
        KeyH => 35,
        KeyJ => 36,
        KeyK => 37,
        KeyL => 38,
        Semicolon => 39,
        Quote => 40,
        Backquote => 41,
        ShiftLeft => 42,
        Backslash => 43,
        KeyZ => 44,
        KeyX => 45,
        KeyC => 46,
        KeyV => 47,
        KeyB => 48,
        KeyN => 49,
        KeyM => 50,
        Comma => 51,
        Period => 52,
        Slash => 53,
        ShiftRight => 54,
        NumpadMultiply => 55,
        AltLeft => 56,
        Space => 57,
        CapsLock => 58,
        F1 => 59,
        F2 => 60,
        F3 => 61,
        F4 => 62,
        F5 => 63,
        F6 => 64,
        F7 => 65,
        F8 => 66,
        F9 => 67,
        F10 => 68,
        NumLock => 69,
        ScrollLock => 70,
        Numpad7 => 71,
        Numpad8 => 72,
        Numpad9 => 73,
        NumpadSubtract => 74,
        Numpad4 => 75,
        Numpad5 => 76,
        Numpad6 => 77,
        NumpadAdd => 78,
        Numpad1 => 79,
        Numpad2 => 80,
        Numpad3 => 81,
        Numpad0 => 82,
        NumpadDecimal => 83,
        IntlBackslash => 86,
        F11 => 87,
        F12 => 88,
        NumpadEnter => 96,
        ControlRight => 97,
        NumpadDivide => 98,
        AltRight => 100,
        Home => 102,
        ArrowUp => 103,
        PageUp => 104,
        ArrowLeft => 105,
        ArrowRight => 106,
        End => 107,
        ArrowDown => 108,
        PageDown => 109,
        Insert => 110,
        Delete => 111,
        SuperLeft => 125,
        SuperRight => 126,
        ContextMenu => 127,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(key: Key, code: Code, text: Option<&str>, modifiers: Modifiers) -> KeyInput {
        let event = keyboard::Event::KeyPressed {
            key: key.clone(),
            modified_key: key,
            physical_key: Physical::Code(code),
            location: keyboard::Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        };
        key_input(&event, 0).expect("mapped")
    }

    #[test]
    fn letters_follow_the_layout() {
        // AZERTY: the key in the Q position types "a".
        let k = press(Key::Character("a".into()), Code::KeyQ, Some("a"), Modifiers::empty());
        assert_eq!(k.windows_key_code, 'A' as i32);
        assert_eq!(k.native_key_code, 16 + 8);
        assert_eq!(k.text.as_deref(), Some("a"));
    }

    #[test]
    fn ctrl_c() {
        let k = press(Key::Character("c".into()), Code::KeyC, Some("\u{3}"), Modifiers::CTRL);
        assert_eq!(k.windows_key_code, 'C' as i32);
        assert_eq!(k.modifiers, flags::CONTROL);
        assert_eq!(k.text, None, "control characters aren't typed");
    }

    #[test]
    fn enter_types_a_newline_but_backspace_does_not() {
        let enter = press(Key::Named(Named::Enter), Code::Enter, Some("\r"), Modifiers::empty());
        assert_eq!((enter.windows_key_code, enter.text.as_deref()), (0x0D, Some("\r")));
        let bs = press(Key::Named(Named::Backspace), Code::Backspace, Some("\u{8}"), Modifiers::empty());
        assert_eq!((bs.windows_key_code, bs.text), (0x08, None));
    }

    #[test]
    fn punctuation_uses_the_physical_key() {
        let k = press(Key::Character("-".into()), Code::Minus, Some("-"), Modifiers::empty());
        assert_eq!(k.windows_key_code, 0xBD);
    }
}
