use windows::core::Result;

use crate::registry::UserKey;

const RUN: UserKey = UserKey(r"Software\Microsoft\Windows\CurrentVersion\Run");
const APPROVED: UserKey =
    UserKey(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run");
const HELD_BACK: u8 = 0b1;

/// One of the programs that Windows starts when this user signs in.
#[derive(Clone, Copy, Debug)]
pub struct Autostart(pub &'static str);

impl Autostart {
    pub fn command(self) -> Option<String> {
        RUN.text(self.0)
    }

    pub fn set(self, command: Option<&str>) -> Result<()> {
        match command {
            Some(command) => {
                RUN.write_text(self.0, command)?;
                APPROVED.forget(self.0)
            }
            None => RUN.forget(self.0),
        }
    }

    /// Whether the entry was switched off in Windows' own list, such as in the Task Manager.
    pub fn is_held_back(self) -> bool {
        let state = APPROVED.bytes(self.0).unwrap_or_default();
        state.first().is_some_and(|first| first & HELD_BACK != 0)
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Registry::REG_BINARY;

    use super::*;

    const ENTRY: Autostart = Autostart("Serenade test entry");

    struct Cleaned;

    impl Drop for Cleaned {
        fn drop(&mut self) {
            let _ = ENTRY.set(None);
            let _ = APPROVED.forget(ENTRY.0);
        }
    }

    #[test]
    fn an_entry_comes_changes_and_goes() {
        let _cleaned = Cleaned;
        assert_eq!(ENTRY.command(), None);
        assert!(!ENTRY.is_held_back());
        for command in [r#""C:\Käse\app.exe" --tray"#, "other"] {
            ENTRY.set(Some(command)).unwrap();
            assert_eq!(ENTRY.command().as_deref(), Some(command));
        }
        APPROVED.write(ENTRY.0, REG_BINARY, &[3; 12]).unwrap();
        assert!(ENTRY.is_held_back());
        ENTRY.set(Some("again")).unwrap();
        assert!(!ENTRY.is_held_back());
        ENTRY.set(None).unwrap();
        assert_eq!(ENTRY.command(), None);
        ENTRY.set(None).unwrap();
    }
}
