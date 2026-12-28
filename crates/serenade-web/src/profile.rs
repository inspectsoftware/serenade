use std::{
    fs, io,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

const PREFIX: &str = "session-";
const LEFTOVER_PREFIX: &str = "leftover-";
const BROWSER_NEEDS_TO_END: Duration = Duration::from_secs(10);

pub struct SessionProfile {
    folder: PathBuf,
}

impl SessionProfile {
    pub fn create(data: &Path) -> io::Result<Self> {
        let parent = data.join("web");
        fs::create_dir_all(&parent)?;
        remove_leftovers(&parent)?;
        let folder = parent.join(format!("{PREFIX}{}", random_name()));
        fs::create_dir(&folder)?;
        Ok(Self { folder })
    }

    pub fn folder(&self) -> &Path {
        &self.folder
    }
}

impl Drop for SessionProfile {
    fn drop(&mut self) {
        let give_up = Instant::now() + BROWSER_NEEDS_TO_END;
        while fs::remove_dir_all(&self.folder).is_err() && self.folder.exists() {
            if Instant::now() > give_up {
                eprintln!("a sign-in profile is still in use, the next start removes it");
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn remove_leftovers(parent: &Path) -> io::Result<()> {
    for entry in fs::read_dir(parent)?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PREFIX) {
            let unused = parent.join(format!("{LEFTOVER_PREFIX}{}", random_name()));
            if fs::rename(entry.path(), &unused).is_ok() {
                let _ = fs::remove_dir_all(unused);
            }
        } else if name.starts_with(LEFTOVER_PREFIX) {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
    Ok(())
}

fn random_name() -> String {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).expect("Windows always has random numbers");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let folder = std::env::temp_dir().join(format!("serenade profile test {}", random_name()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_profile_is_gone_after_use() {
        let data = scratch();
        let profile = SessionProfile::create(&data).unwrap();
        fs::write(profile.folder().join("Cookies"), "secret").unwrap();
        drop(profile);
        assert_eq!(fs::read_dir(data.join("web")).unwrap().count(), 0);
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn leftovers_go_but_a_profile_in_use_and_other_folders_stay() {
        let data = scratch();
        let web = data.join("web");
        for folder in ["session-old", "leftover-older", "guest", "session-busy"] {
            fs::create_dir_all(web.join(folder)).unwrap();
        }
        let in_use = fs::File::create(web.join("session-busy").join("Cookies")).unwrap();
        let profile = SessionProfile::create(&data).unwrap();
        assert!(!web.join("session-old").exists());
        assert!(!web.join("leftover-older").exists());
        assert!(web.join("guest").exists());
        assert!(web.join("session-busy").join("Cookies").exists());
        drop((profile, in_use));
        fs::remove_dir_all(data).unwrap();
    }
}
