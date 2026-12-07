//! Shared Win32 EDIT shortcuts; native controls own clipboard and undo state.
#[cfg(windows)]
mod native;
#[cfg(all(windows, test))]
pub(crate) use native::tests::assert_select_all;
#[cfg(windows)]
pub(crate) use native::{install, install_combo};

#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Command {
    SelectAll,
    Copy,
    Cut,
    Paste,
    Undo,
    Ignore,
}

#[cfg(any(windows, test))]
fn command(character: usize, alt: bool, read_only: bool) -> Option<Command> {
    if alt {
        return None;
    }
    let command = match character {
        1 => Command::SelectAll,
        3 => Command::Copy,
        22 => Command::Paste,
        24 => Command::Cut,
        26 => Command::Undo,
        _ => return None,
    };
    Some(
        if read_only && matches!(command, Command::Cut | Command::Paste | Command::Undo) {
            Command::Ignore
        } else {
            command
        },
    )
}

#[cfg(test)]
#[path = "text_edit_tests.rs"]
mod tests;
