mod signer;

use std::{fs, path::PathBuf, time::SystemTime};

use minisign::KeyPair;
use serenade_core::Version;
use serenade_net::{Net, NetError};
use serenade_services::{
    Cause, FetchError, Keys, Update, UpdateError, Updates,
    update::{Installer, Latest, SCHEMA, SYSTEM, signed_as, take_waiting},
};
use tempfile::TempDir;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};

use self::signer::{Signer, pair, sign};

const RELEASES: &str = "/github.com/inspectsoftware/serenade/releases";
const INSTALLER: &[u8] = b"the program that installs the new version";
const NAME: &str = "Serenade-99.0.1-setup.exe";

struct Rig {
    server: MockServer,
    folder: TempDir,
    signer: Signer,
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

impl Rig {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
            signer: Signer::new(),
        }
    }

    fn place(&self) -> PathBuf {
        self.folder.path().join("updates")
    }

    fn updates(&self) -> Updates {
        self.updates_with(self.signer.keys())
    }

    fn updates_with(&self, keys: Keys) -> Updates {
        let net = Net::with_stand_in(*self.server.address()).unwrap();
        Updates::new(net, self.place(), keys)
    }

    fn latest(&self, number: &str) -> Latest {
        let file = self.folder.path().join(NAME);
        fs::write(&file, INSTALLER).unwrap();
        Latest {
            schema: SCHEMA,
            version: version(number),
            installers: vec![Installer::of(&file).unwrap()],
        }
    }

    async fn serve(&self, at: &str, body: impl Into<Vec<u8>>) {
        Mock::given(path(format!("{RELEASES}/{at}")))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(body))
            .mount(&self.server)
            .await;
    }

    async fn release(&self, text: &str, signature: &str) {
        self.server.reset().await;
        self.serve("latest/download/latest.json", text).await;
        self.serve("latest/download/latest.json.minisig", signature)
            .await;
    }

    async fn release_signed(&self, key: &KeyPair, latest: &Latest) {
        let text = serde_json::to_string(latest).unwrap();
        let signature = sign(key, &text, &signed_as(latest.version));
        self.release(&text, &signature).await;
    }

    async fn look(&self) -> Result<Option<Update>, UpdateError> {
        self.updates().look(Cause::Asked, SystemTime::now()).await
    }
}

#[tokio::test]
async fn a_newer_version_is_found_kept_and_downloaded_once() {
    let rig = Rig::new().await;
    assert_eq!(rig.updates().known(), None);
    rig.release_signed(&rig.signer.release, &rig.latest("99.0.1"))
        .await;
    rig.serve(&format!("download/v99.0.1/{NAME}"), INSTALLER)
        .await;
    let update = rig.look().await.unwrap().unwrap();
    assert_eq!(update.version, version("99.0.1"));
    assert_eq!(update.bytes(), INSTALLER.len());
    assert_eq!(
        update.page().as_str(),
        "https://github.com/inspectsoftware/serenade/releases/tag/v99.0.1"
    );
    let later = rig.updates();
    assert_eq!(later.known(), Some(update.clone()));

    fs::write(rig.place().join("Serenade-1.0.0-setup.exe"), "old").unwrap();
    let file = later.fetch(&update).await.unwrap();
    assert_eq!(fs::read(&file).unwrap(), INSTALLER);
    assert_eq!(file.file_name().unwrap(), NAME);
    assert!(!rig.place().join("Serenade-1.0.0-setup.exe").exists());
    let asked = rig.server.received_requests().await.unwrap().len();
    later.fetch(&update).await.unwrap();
    assert_eq!(
        rig.server.received_requests().await.unwrap().len(),
        asked,
        "a whole installer is not loaded again"
    );
    later.tidy_up();
    assert!(!file.exists());
    assert_eq!(rig.updates().known(), Some(update));
}

#[tokio::test]
async fn a_downloaded_installer_waits_for_one_start() {
    let rig = Rig::new().await;
    let waiting = || take_waiting(rig.place(), &rig.signer.keys());
    assert_eq!(waiting(), None);
    for number in ["99.0.1", "99.0.2"] {
        rig.release_signed(&rig.signer.release, &rig.latest(number))
            .await;
        rig.serve(&format!("download/v{number}/{NAME}"), INSTALLER)
            .await;
        rig.updates().tidy_up();
        let update = rig.look().await.unwrap().unwrap();
        assert_eq!(waiting(), None, "nothing is downloaded yet");
        let file = rig.updates().fetch(&update).await.unwrap();
        fs::write(&file, "changed on the disk").unwrap();
        assert_eq!(waiting(), None);
        fs::write(&file, INSTALLER).unwrap();
        assert_eq!(take_waiting(rig.place(), &Keys::default()), None);
        assert_eq!(waiting(), Some(file));
        assert_eq!(waiting(), None, "a version is tried once");
    }
}

#[tokio::test]
async fn the_spare_key_signs_too_and_no_other() {
    let rig = Rig::new().await;
    let latest = rig.latest("99.0.1");
    rig.release_signed(&rig.signer.spare, &latest).await;
    assert!(rig.look().await.unwrap().is_some());
    for wrong in [&pair(), &rig.signer.fixes] {
        rig.release_signed(wrong, &latest).await;
        assert!(matches!(rig.look().await, Err(UpdateError::WronglySigned)));
    }
    let text = serde_json::to_string(&latest).unwrap();
    for other_purpose in ["Serenade rules 2", "Serenade release 99.0.2"] {
        rig.release(&text, &sign(&rig.signer.spare, &text, other_purpose))
            .await;
        assert!(matches!(rig.look().await, Err(UpdateError::WronglySigned)));
    }
    let without = rig.updates_with(Keys::default());
    let answer = without.look(Cause::Asked, SystemTime::now()).await;
    assert!(matches!(answer, Err(UpdateError::NoKey)));
}

#[tokio::test]
async fn the_same_or_an_older_version_is_no_update() {
    let rig = Rig::new().await;
    rig.release_signed(&rig.signer.release, &rig.latest("99.0.1"))
        .await;
    assert!(rig.look().await.unwrap().is_some());
    for old in [Version::own().to_string(), "0.0.1".to_owned()] {
        rig.release_signed(&rig.signer.release, &rig.latest(&old))
            .await;
        assert_eq!(rig.look().await.unwrap(), None);
        assert_eq!(rig.updates().known(), None);
    }
}

#[tokio::test]
async fn a_damaged_cut_off_or_missing_installer_is_not_handed_out() {
    let rig = Rig::new().await;
    let latest = rig.latest("99.0.1");
    let at = format!("download/v99.0.1/{NAME}");
    let mut damaged = INSTALLER.to_vec();
    damaged[3] ^= 1;
    let longer = [INSTALLER, b"!"].concat();
    for wrong in [damaged, INSTALLER[..20].to_vec(), longer] {
        rig.release_signed(&rig.signer.release, &latest).await;
        rig.serve(&at, wrong).await;
        let update = rig.look().await.unwrap().unwrap();
        let answer = rig.updates().fetch(&update).await;
        assert!(matches!(answer, Err(UpdateError::Damaged)));
        assert!(!rig.place().join(NAME).exists());
    }
    rig.release_signed(&rig.signer.release, &latest).await;
    let update = rig.look().await.unwrap().unwrap();
    let answer = rig.updates().fetch(&update).await;
    assert!(matches!(
        answer,
        Err(UpdateError::NotFetched(FetchError::Net(NetError::Status(
            404
        ))))
    ));

    fs::write(rig.place().join(NAME), "changed on the disk").unwrap();
    assert!(rig.updates().fetch(&update).await.is_err());
}

#[tokio::test]
async fn lists_for_other_systems_and_strange_lists_are_not_used() {
    let rig = Rig::new().await;
    let other_system = |latest: &mut Latest| latest.installers[0].system = "windows-arm64".into();
    let way_out = |latest: &mut Latest| latest.installers[0].file = r"..\evil.exe".into();
    let no_program = |latest: &mut Latest| latest.installers[0].file = "Serenade.bat".into();
    let huge = |latest: &mut Latest| latest.installers[0].bytes = usize::MAX;
    let later_format = |latest: &mut Latest| latest.schema = 2;
    let changes: [fn(&mut Latest); 5] = [other_system, way_out, no_program, huge, later_format];
    for change in changes {
        let mut latest = rig.latest("99.0.1");
        change(&mut latest);
        rig.release_signed(&rig.signer.release, &latest).await;
        assert!(matches!(rig.look().await, Err(UpdateError::Unusable(_))));
    }
    let mut both = rig.latest("99.0.1");
    let mut other = both.installers[0].clone();
    other.system = "windows-arm64".into();
    both.installers.insert(0, other);
    rig.release_signed(&rig.signer.release, &both).await;
    let update = rig.look().await.unwrap().unwrap();
    assert_eq!(both.installers[1].system, SYSTEM);
    assert_eq!(update.version, version("99.0.1"));

    let login = "<html>Welcome to our hotel</html>";
    rig.release(login, login).await;
    assert!(matches!(rig.look().await, Err(UpdateError::WronglySigned)));
    assert_eq!(rig.updates().known(), Some(update));
}
