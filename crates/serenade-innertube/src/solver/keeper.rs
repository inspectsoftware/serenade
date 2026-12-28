use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use serde::{Deserialize, Serialize};
use serenade_core::{
    Token,
    rules::{SolverFile, SolverFiles},
};
use serenade_net::{Call, Net};
use serenade_store::whole_file;
use sha2::{Digest, Sha256};
use tokio::sync::watch;

use super::{Challenges, PlayerScript, Scripts, Solver};
use crate::TubeError;

const MOST_KEPT: usize = 3;
const LIBRARY_FILE: &str = "lib";
const CORE_FILE: &str = "core";
const EXAMPLE_N: &str = "ZdZIqFPQK-Ty8wId";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SolverState {
    #[default]
    Off,
    Preparing,
    Ready,
    Failed,
}

/// Keeps a solver for the player version that YouTube uses at the moment.
pub struct SolverKeeper {
    net: Net,
    folder: PathBuf,
    scripts: Mutex<Arc<Scripts>>,
    ready: Mutex<Option<Solver>>,
    state: watch::Sender<SolverState>,
    has_trouble: AtomicBool,
    turn: tokio::sync::Mutex<()>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    signature_timestamp: u32,
    prepared: String,
}

impl SolverKeeper {
    pub fn new(net: Net, folder: PathBuf) -> Self {
        Self {
            net,
            folder,
            scripts: Mutex::new(Scripts::built_in()),
            ready: Mutex::default(),
            state: watch::Sender::default(),
            has_trouble: AtomicBool::new(false),
            turn: tokio::sync::Mutex::default(),
        }
    }

    pub fn ready(&self) -> Option<Solver> {
        lock(&self.ready).clone()
    }

    pub fn state(&self) -> watch::Receiver<SolverState> {
        self.state.subscribe()
    }

    /// Whether the solver files stopped working since this was asked last.
    pub fn take_trouble(&self) -> bool {
        self.has_trouble.swap(false, Ordering::AcqRel)
    }

    pub fn note_trouble(&self) {
        self.has_trouble.store(true, Ordering::Release);
    }

    pub async fn look(&self, wanted: &SolverFiles) -> Result<(), TubeError> {
        let _turn = self.turn.lock().await;
        let outcome = self.prepare(wanted).await;
        if matches!(outcome, Err(TubeError::Solver(_) | TubeError::Changed(_))) {
            self.note_trouble();
        }
        self.tell(if self.ready().is_some() {
            SolverState::Ready
        } else {
            SolverState::Failed
        });
        outcome
    }

    async fn prepare(&self, wanted: &SolverFiles) -> Result<(), TubeError> {
        self.renew_scripts(wanted).await;
        let scripts = lock(&self.scripts).clone();
        let version = PlayerScript::newest_version(&self.net).await?;
        let is_same =
            |ready: &Solver| ready.version == version && ready.scripts.version == scripts.version;
        if self.ready().as_ref().is_some_and(is_same) {
            return Ok(());
        }
        let file = format!("{version}-{}.json", scripts.version);
        let file = self.folder.join(file);
        let solver = match Kept::read(&file) {
            Some(kept) => kept.solver(version, scripts),
            None => {
                if self.ready().is_none() {
                    self.tell(SolverState::Preparing);
                }
                let script = PlayerScript::fetch(&self.net, version).await?;
                let solver = Solver::prepare(script, scripts).await?;
                solver.solve(example()).await?;
                if let Err(error) = Kept::write(&file, &solver) {
                    tracing::warn!(%error, "the prepared solver is not kept");
                }
                solver
            }
        };
        *lock(&self.ready) = Some(solver);
        Ok(())
    }

    async fn renew_scripts(&self, wanted: &SolverFiles) {
        let is_known = lock(&self.scripts).version == wanted.version;
        if is_known || wanted.files.is_empty() {
            return;
        }
        match self.fetch_scripts(wanted).await {
            Ok(scripts) => *lock(&self.scripts) = Arc::new(scripts),
            Err(error) => {
                tracing::warn!(%error, "the new solver files are not used");
            }
        }
    }

    async fn fetch_scripts(&self, wanted: &SolverFiles) -> Result<Scripts, TubeError> {
        let is_plain = |letter: char| letter.is_ascii_alphanumeric() || ".-".contains(letter);
        if !wanted.version.chars().all(is_plain) {
            return Err(TubeError::Changed("the solver files have an odd version"));
        }
        let find = |name: &str| {
            let file = wanted.files.iter().find(|file| file.name == name);
            file.ok_or(TubeError::Changed("a solver file is missing"))
        };
        let (library, core) = (find(LIBRARY_FILE)?, find(CORE_FILE)?);
        Ok(Scripts {
            version: wanted.version.clone(),
            library: self.fetch_script(&wanted.version, library).await?.into(),
            core: self.fetch_script(&wanted.version, core).await?.into(),
        })
    }

    async fn fetch_script(&self, version: &str, file: &SolverFile) -> Result<String, TubeError> {
        let place = self.folder.join(format!("{version}-{}.js", file.name));
        let kept = whole_file::read(&place).ok().flatten();
        if let Some(text) = kept.and_then(|bytes| checked(bytes, file)) {
            return Ok(text);
        }
        let answer = self.net.send(Call::get(file.url.clone())).await?;
        let text = checked(answer.body.to_vec(), file)
            .ok_or(TubeError::Changed("a solver file has a wrong checksum"))?;
        if let Err(error) = whole_file::write(&place, text.as_bytes()) {
            tracing::warn!(%error, "a solver file is not kept");
        }
        Ok(text)
    }

    #[cfg(test)]
    pub(crate) fn pretend(&self, is_ready: bool) {
        let kept = Kept {
            signature_timestamp: 7,
            prepared: String::new(),
        };
        let solver = kept.solver("pretended".to_owned(), Scripts::built_in());
        *lock(&self.ready) = is_ready.then_some(solver);
    }

    fn tell(&self, state: SolverState) {
        self.state
            .send_if_modified(|told| std::mem::replace(told, state) != state);
    }
}

impl Kept {
    fn read(file: &Path) -> Option<Self> {
        serde_json::from_slice(&whole_file::read(file).ok()??).ok()
    }

    fn write(file: &Path, solver: &Solver) -> io::Result<()> {
        let kept = Self {
            signature_timestamp: solver.signature_timestamp,
            prepared: solver.prepared.to_string(),
        };
        whole_file::write(file, &serde_json::to_vec(&kept)?)?;
        file.parent().map_or(Ok(()), forget_old)
    }

    fn solver(self, version: String, scripts: Arc<Scripts>) -> Solver {
        Solver {
            version,
            signature_timestamp: self.signature_timestamp,
            prepared: self.prepared.into(),
            scripts,
        }
    }
}

fn forget_old(folder: &Path) -> io::Result<()> {
    let mut kept: Vec<_> = fs::read_dir(folder)?
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|it| it == "json"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    kept.sort();
    let old = kept.len().saturating_sub(MOST_KEPT);
    kept[..old]
        .iter()
        .try_for_each(|(_, path)| fs::remove_file(path))
}

fn checked(bytes: Vec<u8>, file: &SolverFile) -> Option<String> {
    let digest = Sha256::digest(&bytes);
    let digits: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let is_right = digits.eq_ignore_ascii_case(&file.sha256);
    is_right.then(|| String::from_utf8(bytes).ok())?
}

fn example() -> Challenges {
    let signature: String = (b'!'..=b'~').chain(b'0'..=b'9').map(char::from).collect();
    Challenges {
        n: Some(Token::new(EXAMPLE_N)),
        signature: Some(Token::new(signature)),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

    use super::*;

    const VERSION: &str = "0123abcd";

    fn built_in() -> SolverFiles {
        SolverFiles {
            version: Scripts::built_in().version.clone(),
            files: Vec::new(),
        }
    }

    async fn rig() -> (MockServer, tempfile::TempDir, SolverKeeper) {
        let server = MockServer::start().await;
        let folder = tempfile::tempdir().unwrap();
        let net = Net::with_stand_in(*server.address()).unwrap();
        let keeper = SolverKeeper::new(net, folder.path().to_owned());
        Mock::given(path("/www.youtube.com/iframe_api"))
            .respond_with(
                ResponseTemplate::new(200).set_body_string(format!("/player/{VERSION}/x.js")),
            )
            .mount(&server)
            .await;
        (server, folder, keeper)
    }

    fn write(folder: &Path, version: &str) {
        let solver = Kept {
            signature_timestamp: 7,
            prepared: "x".into(),
        }
        .solver(version.to_owned(), Scripts::built_in());
        let name = format!("{version}-{}.json", solver.scripts.version);
        Kept::write(&folder.join(name), &solver).unwrap();
    }

    #[tokio::test]
    async fn a_player_version_seen_before_is_ready_at_once() {
        let (server, folder, keeper) = rig().await;
        write(folder.path(), VERSION);
        assert!(keeper.ready().is_none());
        assert_eq!(*keeper.state().borrow(), SolverState::Off);
        for _ in 0..2 {
            keeper.look(&built_in()).await.unwrap();
        }
        let ready = keeper.ready().unwrap();
        assert_eq!(
            (ready.version.as_str(), ready.signature_timestamp),
            (VERSION, 7)
        );
        assert_eq!(*keeper.state().borrow(), SolverState::Ready);
        assert!(!keeper.take_trouble());
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_script_the_solver_does_not_understand_is_trouble_once() {
        let (server, _folder, keeper) = rig().await;
        let script = format!("/www.youtube.com/s/player/{VERSION}/player_ias.vflset/en_US/base.js");
        Mock::given(path(script))
            .respond_with(ResponseTemplate::new(200).set_body_string("var x={sts:20802};"))
            .mount(&server)
            .await;
        assert!(keeper.look(&built_in()).await.is_err());
        assert_eq!(*keeper.state().borrow(), SolverState::Failed);
        assert!(keeper.ready().is_none());
        assert!(keeper.take_trouble() && !keeper.take_trouble());
    }

    #[tokio::test]
    async fn new_solver_files_need_the_right_checksum() {
        let (server, folder, keeper) = rig().await;
        Mock::given(path("/github.com/files/x.js"))
            .respond_with(ResponseTemplate::new(200).set_body_string("abc"))
            .mount(&server)
            .await;
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let files = |sha256: &str| SolverFiles {
            version: "9.9.9".into(),
            files: [LIBRARY_FILE, CORE_FILE]
                .map(|name| SolverFile {
                    name: name.into(),
                    url: "https://github.com/files/x.js".parse().unwrap(),
                    sha256: sha256.into(),
                })
                .to_vec(),
        };
        keeper.renew_scripts(&files(&"0".repeat(64))).await;
        assert_eq!(lock(&keeper.scripts).version, super::super::VERSION);
        keeper.renew_scripts(&files(abc)).await;
        let scripts = lock(&keeper.scripts).clone();
        assert_eq!((scripts.version.as_str(), &*scripts.core), ("9.9.9", "abc"));
        assert!(folder.path().join("9.9.9-core.js").exists());
    }

    #[test]
    fn only_the_newest_versions_stay_on_the_disk() {
        let folder = tempfile::tempdir().unwrap();
        for version in ["1", "2", "3", "4", "5"] {
            write(folder.path(), version);
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let mut names: Vec<_> = fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        let starts: Vec<_> = names.iter().map(|name| &name[..1]).collect();
        assert_eq!(starts, ["3", "4", "5"]);
    }
}
