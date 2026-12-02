//! Port of Swift SelfTest case 8, adapted to the evdev source table:
//! same Android destinations as the macOS assertions.

use core_input::*;

#[test]
fn selftest8_keycode_mapping() {
    // Swift: kVK_ANSI_C -> 31, kVK_Return -> 66
    assert_eq!(map_keycode(46), Some(31)); // evdev KEY_C
    assert_eq!(map_keycode(28), Some(66)); // evdev KEY_ENTER
    assert_eq!(map_gtk_hardware_code(46 + 8), Some(31)); // GTK hw code
}

#[test]
fn selftest8_meta_mapping() {
    // Swift: Command+Shift with mapCommandToCtrl -> CTRL|SHIFT.
    // Linux equivalent: Super+Shift.
    let mods = Modifiers { meta_: true, shift: true, ..Default::default() };
    assert_eq!(map_modifiers(&mods, true), META_CTRL_ON | META_SHIFT_ON);
    // Without remapping, Super stays META.
    assert_eq!(map_modifiers(&mods, false), META_META_ON | META_SHIFT_ON);
}

#[test]
fn table_spot_checks() {
    assert_eq!(map_keycode(30), Some(29)); // A
    assert_eq!(map_keycode(44), Some(54)); // Z
    assert_eq!(map_keycode(11), Some(7)); // 0
    assert_eq!(map_keycode(2), Some(8)); // 1
    assert_eq!(map_keycode(10), Some(16)); // 9
    assert_eq!(map_keycode(59), Some(131)); // F1
    assert_eq!(map_keycode(88), Some(142)); // F12
    assert_eq!(map_keycode(14), Some(67)); // Backspace -> DEL
    assert_eq!(map_keycode(111), Some(112)); // Delete -> FORWARD_DEL
    assert_eq!(map_keycode(999), None); // unmapped
}
