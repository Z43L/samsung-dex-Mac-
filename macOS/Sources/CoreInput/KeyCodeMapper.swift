import Foundation
import AppKit
import Carbon.HIToolbox

/// Maps macOS virtual keycodes and modifier flags to Android KeyEvent keycodes and metaState.
public enum KeyCodeMapper {
    // Android KeyEvent.META_* flags
    public static let metaShiftOn: Int32 = 0x00000001
    public static let metaAltOn: Int32 = 0x00000002
    public static let metaCtrlOn: Int32 = 0x00001000
    public static let metaMetaOn: Int32 = 0x00010000
    public static let metaCapsLockOn: Int32 = 0x00100000

    /// Maps macOS NSEvent.ModifierFlags to Android metaState.
    /// When `mapCommandToCtrl` is true (recommended for DeX), macOS Command acts as Ctrl for Cmd+C/V/X/A/Z/W/T.
    public static func mapModifiers(_ flags: NSEvent.ModifierFlags, mapCommandToCtrl: Bool = true) -> Int32 {
        var meta: Int32 = 0
        if flags.contains(.shift) { meta |= metaShiftOn }
        if flags.contains(.option) { meta |= metaAltOn }
        if flags.contains(.control) { meta |= metaCtrlOn }
        if flags.contains(.capsLock) { meta |= metaCapsLockOn }
        if flags.contains(.command) {
            meta |= mapCommandToCtrl ? metaCtrlOn : metaMetaOn
        }
        return meta
    }

    public static func mapKeyCode(_ macKeyCode: UInt16) -> Int32? {
        switch Int(macKeyCode) {
        // Letters A-Z -> Android KEYCODE_A (29) ... KEYCODE_Z (54)
        case kVK_ANSI_A: return 29
        case kVK_ANSI_B: return 30
        case kVK_ANSI_C: return 31
        case kVK_ANSI_D: return 32
        case kVK_ANSI_E: return 33
        case kVK_ANSI_F: return 34
        case kVK_ANSI_G: return 35
        case kVK_ANSI_H: return 36
        case kVK_ANSI_I: return 37
        case kVK_ANSI_J: return 38
        case kVK_ANSI_K: return 39
        case kVK_ANSI_L: return 40
        case kVK_ANSI_M: return 41
        case kVK_ANSI_N: return 42
        case kVK_ANSI_O: return 43
        case kVK_ANSI_P: return 44
        case kVK_ANSI_Q: return 45
        case kVK_ANSI_R: return 46
        case kVK_ANSI_S: return 47
        case kVK_ANSI_T: return 48
        case kVK_ANSI_U: return 49
        case kVK_ANSI_V: return 50
        case kVK_ANSI_W: return 51
        case kVK_ANSI_X: return 52
        case kVK_ANSI_Y: return 53
        case kVK_ANSI_Z: return 54

        // Digits 0-9 -> Android KEYCODE_0 (7) ... KEYCODE_9 (16)
        case kVK_ANSI_0: return 7
        case kVK_ANSI_1: return 8
        case kVK_ANSI_2: return 9
        case kVK_ANSI_3: return 10
        case kVK_ANSI_4: return 11
        case kVK_ANSI_5: return 12
        case kVK_ANSI_6: return 13
        case kVK_ANSI_7: return 14
        case kVK_ANSI_8: return 15
        case kVK_ANSI_9: return 16

        // Control / Navigation
        case kVK_Return: return 66          // KEYCODE_ENTER
        case kVK_Tab: return 61             // KEYCODE_TAB
        case kVK_Space: return 62           // KEYCODE_SPACE
        case kVK_Delete: return 67          // KEYCODE_DEL (Backspace)
        case kVK_ForwardDelete: return 112  // KEYCODE_FORWARD_DEL
        case kVK_Escape: return 111         // KEYCODE_ESCAPE
        case kVK_UpArrow: return 19         // KEYCODE_DPAD_UP
        case kVK_DownArrow: return 20       // KEYCODE_DPAD_DOWN
        case kVK_LeftArrow: return 21       // KEYCODE_DPAD_LEFT
        case kVK_RightArrow: return 22      // KEYCODE_DPAD_RIGHT
        case kVK_Home: return 122           // KEYCODE_MOVE_HOME
        case kVK_End: return 123            // KEYCODE_MOVE_END
        case kVK_PageUp: return 92          // KEYCODE_PAGE_UP
        case kVK_PageDown: return 93        // KEYCODE_PAGE_DOWN

        // Punctuation
        case kVK_ANSI_Minus: return 69
        case kVK_ANSI_Equal: return 70
        case kVK_ANSI_LeftBracket: return 71
        case kVK_ANSI_RightBracket: return 72
        case kVK_ANSI_Backslash: return 73
        case kVK_ANSI_Semicolon: return 74
        case kVK_ANSI_Quote: return 75
        case kVK_ANSI_Slash: return 76
        case kVK_ANSI_Comma: return 55
        case kVK_ANSI_Period: return 56
        case kVK_ANSI_Grave: return 68

        // Function keys F1-F12 -> 131...142
        case kVK_F1: return 131
        case kVK_F2: return 132
        case kVK_F3: return 133
        case kVK_F4: return 134
        case kVK_F5: return 135
        case kVK_F6: return 136
        case kVK_F7: return 137
        case kVK_F8: return 138
        case kVK_F9: return 139
        case kVK_F10: return 140
        case kVK_F11: return 141
        case kVK_F12: return 142

        // Modifiers
        case kVK_Shift: return 59
        case kVK_RightShift: return 60
        case kVK_Option: return 57
        case kVK_RightOption: return 58
        case kVK_Control: return 113
        case kVK_RightControl: return 114
        case kVK_Command: return 117
        case kVK_RightCommand: return 118
        case kVK_CapsLock: return 115

        default:
            return nil
        }
    }
}
