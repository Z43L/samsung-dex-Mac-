//! Key mapping for Linux — port of Swift `CoreInput/KeyCodeMapper.swift`.
//!
//! The destination table (Android keycodes + META_* flags) is identical
//! to the macOS app; the source changes from Carbon virtual keycodes to
//! **evdev keycodes** (linux/input-event-codes.h), which is what GTK4
//! hands us via `EventControllerKey` hardware keycodes on both X11 and
//! Wayland. GTK reports hardware_code = evdev code + 8.

// Android KeyEvent.META_* flags (identical to the Swift constants).
pub const META_SHIFT_ON: i32 = 0x0000_0001;
pub const META_ALT_ON: i32 = 0x0000_0002;
pub const META_CTRL_ON: i32 = 0x0000_1000;
pub const META_META_ON: i32 = 0x0001_0000;
pub const META_CAPS_LOCK_ON: i32 = 0x0010_0000;

/// Modifier state as tracked from evdev key events.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct Modifiers {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
    pub meta_: bool,
    pub caps_lock: bool,
}

/// Maps evdev modifier state to Android metaState. On Linux the Super
/// (Meta) key plays the macOS Command role: with `map_meta_to_ctrl`
/// (recommended for DeX) Super acts as Ctrl for Super+C/V/X/A/Z/W/T.
pub fn map_modifiers(m: &Modifiers, map_meta_to_ctrl: bool) -> i32 {
    let mut meta = 0i32;
    if m.shift {
        meta |= META_SHIFT_ON;
    }
    if m.alt {
        meta |= META_ALT_ON;
    }
    if m.ctrl {
        meta |= META_CTRL_ON;
    }
    if m.caps_lock {
        meta |= META_CAPS_LOCK_ON;
    }
    if m.meta_ {
        meta |= if map_meta_to_ctrl { META_CTRL_ON } else { META_META_ON };
    }
    meta
}

/// evdev keycode -> Android keycode. `None` = unmapped (ignored), like
/// the Swift mapper's default case.
pub fn map_keycode(evdev: u32) -> Option<i32> {
    // Evdev constants (linux/input-event-codes.h)
    const KEY_ESC: u32 = 1;
    const KEY_1: u32 = 2; // .. KEY_9 = 10
    const KEY_0: u32 = 11;
    const KEY_MINUS: u32 = 12;
    const KEY_EQUAL: u32 = 13;
    const KEY_BACKSPACE: u32 = 14;
    const KEY_TAB: u32 = 15;
    const KEY_Q: u32 = 16;
    const KEY_W: u32 = 17;
    const KEY_E: u32 = 18;
    const KEY_R: u32 = 19;
    const KEY_T: u32 = 20;
    const KEY_Y: u32 = 21;
    const KEY_U: u32 = 22;
    const KEY_I: u32 = 23;
    const KEY_O: u32 = 24;
    const KEY_P: u32 = 25;
    const KEY_LEFTBRACE: u32 = 26;
    const KEY_RIGHTBRACE: u32 = 27;
    const KEY_ENTER: u32 = 28;
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_A: u32 = 30;
    const KEY_S: u32 = 31;
    const KEY_D: u32 = 32;
    const KEY_F: u32 = 33;
    const KEY_G: u32 = 34;
    const KEY_H: u32 = 35;
    const KEY_J: u32 = 36;
    const KEY_K: u32 = 37;
    const KEY_L: u32 = 38;
    const KEY_SEMICOLON: u32 = 39;
    const KEY_APOSTROPHE: u32 = 40;
    const KEY_GRAVE: u32 = 41;
    const KEY_LEFTSHIFT: u32 = 42;
    const KEY_BACKSLASH: u32 = 43;
    const KEY_Z: u32 = 44;
    const KEY_X: u32 = 45;
    const KEY_C: u32 = 46;
    const KEY_V: u32 = 47;
    const KEY_B: u32 = 48;
    const KEY_N: u32 = 49;
    const KEY_M: u32 = 50;
    const KEY_COMMA: u32 = 51;
    const KEY_DOT: u32 = 52;
    const KEY_SLASH: u32 = 53;
    const KEY_RIGHTSHIFT: u32 = 54;
    const KEY_LEFTALT: u32 = 56;
    const KEY_SPACE: u32 = 57;
    const KEY_CAPSLOCK: u32 = 58;
    const KEY_F1: u32 = 59; // .. KEY_F10 = 68
    const KEY_F11: u32 = 87;
    const KEY_F12: u32 = 88;
    const KEY_RIGHTCTRL: u32 = 97;
    const KEY_RIGHTALT: u32 = 100;
    const KEY_HOME: u32 = 102;
    const KEY_UP: u32 = 103;
    const KEY_PAGEUP: u32 = 104;
    const KEY_LEFT: u32 = 105;
    const KEY_RIGHT: u32 = 106;
    const KEY_END: u32 = 107;
    const KEY_DOWN: u32 = 108;
    const KEY_PAGEDOWN: u32 = 109;
    const KEY_DELETE: u32 = 111;
    const KEY_LEFTMETA: u32 = 125;
    const KEY_RIGHTMETA: u32 = 126;

    Some(match evdev {
        // Letters -> Android KEYCODE_A (29) ... KEYCODE_Z (54)
        KEY_A => 29,
        KEY_B => 30,
        KEY_C => 31,
        KEY_D => 32,
        KEY_E => 33,
        KEY_F => 34,
        KEY_G => 35,
        KEY_H => 36,
        KEY_I => 37,
        KEY_J => 38,
        KEY_K => 39,
        KEY_L => 40,
        KEY_M => 41,
        KEY_N => 42,
        KEY_O => 43,
        KEY_P => 44,
        KEY_Q => 45,
        KEY_R => 46,
        KEY_S => 47,
        KEY_T => 48,
        KEY_U => 49,
        KEY_V => 50,
        KEY_W => 51,
        KEY_X => 52,
        KEY_Y => 53,
        KEY_Z => 54,
        // Digits -> KEYCODE_0 (7) ... KEYCODE_9 (16)
        KEY_0 => 7,
        k if (KEY_1..=KEY_1 + 8).contains(&k) => 8 + (k - KEY_1) as i32,
        // Control / navigation
        KEY_ENTER => 66,
        KEY_TAB => 61,
        KEY_SPACE => 62,
        KEY_BACKSPACE => 67,
        KEY_DELETE => 112,
        KEY_ESC => 111,
        KEY_UP => 19,
        KEY_DOWN => 20,
        KEY_LEFT => 21,
        KEY_RIGHT => 22,
        KEY_HOME => 122,
        KEY_END => 123,
        KEY_PAGEUP => 92,
        KEY_PAGEDOWN => 93,
        // Punctuation
        KEY_MINUS => 69,
        KEY_EQUAL => 70,
        KEY_LEFTBRACE => 71,
        KEY_RIGHTBRACE => 72,
        KEY_BACKSLASH => 73,
        KEY_SEMICOLON => 74,
        KEY_APOSTROPHE => 75,
        KEY_SLASH => 76,
        KEY_COMMA => 55,
        KEY_DOT => 56,
        KEY_GRAVE => 68,
        // Function keys -> 131...142
        k if (KEY_F1..=KEY_F1 + 9).contains(&k) => 131 + (k - KEY_F1) as i32,
        KEY_F11 => 141,
        KEY_F12 => 142,
        // Modifiers
        KEY_LEFTSHIFT => 59,
        KEY_RIGHTSHIFT => 60,
        KEY_LEFTALT => 57,
        KEY_RIGHTALT => 58,
        KEY_LEFTCTRL => 113,
        KEY_RIGHTCTRL => 114,
        KEY_LEFTMETA => 117,
        KEY_RIGHTMETA => 118,
        KEY_CAPSLOCK => 115,
        _ => return None,
    })
}

/// GTK4 hardware keycode (evdev + 8) -> Android keycode.
pub fn map_gtk_hardware_code(hardware_code: u32) -> Option<i32> {
    hardware_code.checked_sub(8).and_then(map_keycode)
}
