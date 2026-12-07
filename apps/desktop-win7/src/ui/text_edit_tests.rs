use super::*;

#[test]
fn control_characters_map_to_native_text_operations() {
    for (character, expected) in [
        (1, Command::SelectAll),
        (3, Command::Copy),
        (22, Command::Paste),
        (24, Command::Cut),
        (26, Command::Undo),
    ] {
        assert_eq!(command(character, false, false), Some(expected));
    }
}

#[test]
fn typing_navigation_and_altgr_are_left_to_the_control() {
    for character in [0, 8, 9, 10, 13, 27, 32, 65, 97, 0x4e2d, 0xd83d] {
        assert_eq!(command(character, false, false), None);
    }
    for character in [1, 3, 22, 24, 26] {
        assert_eq!(command(character, true, false), None);
    }
}

#[test]
fn read_only_controls_allow_selection_and_copy_but_never_mutation() {
    assert_eq!(command(1, false, true), Some(Command::SelectAll));
    assert_eq!(command(3, false, true), Some(Command::Copy));
    for character in [22, 24, 26] {
        assert_eq!(command(character, false, true), Some(Command::Ignore));
    }
}
