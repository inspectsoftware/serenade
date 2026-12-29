use std::path::{Path, PathBuf};

use serenade_core::brand;
use serenade_win::{Autostart, Result};

const ENTRY: Autostart = Autostart(brand::NAME);
const QUIETLY: &str = "--tray";

/// The entry that starts the app with Windows.
#[derive(Clone, Debug)]
pub struct StartEntry {
    command: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartState {
    Off,
    On,
    HeldBack,
}

impl StartEntry {
    pub fn of_this_program() -> Option<Self> {
        let program = std::env::current_exe().ok()?;
        Some(Self {
            command: command(&program),
        })
    }

    pub fn state(&self) -> StartState {
        match ENTRY.command() {
            Some(command) if command == self.command && ENTRY.is_held_back() => {
                StartState::HeldBack
            }
            Some(command) if command == self.command => StartState::On,
            _ => StartState::Off,
        }
    }

    pub fn set(&self, is_on: bool) -> Result<()> {
        ENTRY.set(is_on.then_some(&self.command))
    }

    /// The program may have moved since the entry was made.
    pub fn follow_program(&self) {
        let entry = ENTRY.command();
        if entry.is_some_and(|command| leads_nowhere(&command))
            && let Err(error) = self.set(!ENTRY.is_held_back())
        {
            tracing::warn!(%error, "the start with Windows was not corrected");
        }
    }
}

fn command(program: &Path) -> String {
    format!("\"{}\" {QUIETLY}", program.display())
}

fn program_in(command: &str) -> Option<PathBuf> {
    let (program, _) = command.strip_prefix('"')?.split_once('"')?;
    Some(program.into())
}

fn leads_nowhere(command: &str) -> bool {
    program_in(command).is_none_or(|program| !program.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entry_without_its_program_leads_nowhere() {
        let here = std::env::current_exe().unwrap();
        assert!(!leads_nowhere(&command(&here)));
        assert!(leads_nowhere(&command(&here.join("gone.exe"))));
        assert!(leads_nowhere("serenade.exe"));
        assert_eq!(program_in(&command(&here)), Some(here));
    }
}
