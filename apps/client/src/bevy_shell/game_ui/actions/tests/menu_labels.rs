//! The short key names on the slots.
use super::*;

#[test]
fn hotkey_labels_abbreviate_modifiers_like_the_tibia_bar() {
    assert_eq!(projection::hotkey_label("F1"), "F1");
    assert_eq!(projection::hotkey_label("CTRL+F2"), "CF2");
    assert_eq!(projection::hotkey_label("SHIFT+F12"), "SF12");
    assert_eq!(projection::hotkey_label("ALT+PAGEUP"), "APgUp");
    assert_eq!(projection::hotkey_label("DELETE"), "Del");
    assert_eq!(projection::hotkey_label("SHIFT+ALT+3"), "...t+3");
    assert_eq!(projection::hotkey_label("ALT+SHIFT+3"), "...t+3");
    assert_eq!(projection::hotkey_label("CTRL+F12"), "CF12");
    assert_eq!(projection::hotkey_label("ALT+F12"), "...F12");
    assert_eq!(projection::hotkey_label("ALT+A"), "Alt+A");
    assert_eq!(projection::hotkey_label("CTRL+A"), "...l+A");
    assert_eq!(projection::hotkey_label("KEYPADENTER"), "NEnter");
    assert_eq!(
        projection::hotkey_label("KEYPAD5"),
        projection::hotkey_label("NUMPAD5")
    );
    assert_eq!(projection::hotkey_label("MOUSE5"), "MB5");
    assert_eq!(
        projection::hotkey_label("SUPER+J"),
        if cfg!(target_os = "windows") {
            "Win+J"
        } else {
            "...r+J"
        }
    );
    assert_eq!(projection::hotkey_label(""), "");
}
