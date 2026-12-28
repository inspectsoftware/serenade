use std::{
    fs,
    time::{Duration, SystemTime},
};

use minisign::{KeyAlgorithm, KeyPair};
use serde_json::{Value, json};
use serenade_core::rules::Rules;
use serenade_net::{Net, NetError};
use serenade_services::{Cause, Feed, FeedError, Keys, feed::signed_as};
use tempfile::TempDir;
use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path_regex};

struct Rig {
    server: MockServer,
    folder: TempDir,
    fixes: KeyPair,
    release: KeyPair,
    spare: KeyPair,
    now: SystemTime,
}

fn pair() -> KeyPair {
    KeyPair::generate_unencrypted_keypair(KeyAlgorithm::Ed25519).unwrap()
}

fn rules(serial: u64) -> Value {
    let mut rules = serde_json::to_value(Rules::built_in()).unwrap();
    rules["serial"] = json!(serial);
    rules["clients"]["visionos"]["version"] = json!("9.99");
    rules
}

fn sign(pair: &KeyPair, text: &str, comment: &str) -> String {
    let signature = minisign::sign(None, &pair.sk, text.as_bytes(), Some(comment), None);
    signature.unwrap().into_string()
}

impl Rig {
    async fn new() -> Self {
        Self {
            server: MockServer::start().await,
            folder: tempfile::tempdir().unwrap(),
            fixes: pair(),
            release: pair(),
            spare: pair(),
            now: SystemTime::now(),
        }
    }

    fn feed(&self) -> Feed {
        let text = |pair: &KeyPair| pair.pk.to_box().unwrap().into_string();
        let keys = Keys::read(&text(&self.fixes), &text(&self.release), &text(&self.spare));
        self.feed_with(keys.unwrap())
    }

    fn feed_with(&self, keys: Keys) -> Feed {
        let net = Net::with_stand_in(*self.server.address()).unwrap();
        Feed::new(net, self.folder.path().join("rules"), keys)
    }

    async fn serve(&self, rules: &str, signature: &str) {
        self.server.reset().await;
        for (file, text) in [("rules.json$", rules), ("rules.json.minisig$", signature)] {
            Mock::given(path_regex(file))
                .respond_with(ResponseTemplate::new(200).set_body_string(text))
                .mount(&self.server)
                .await;
        }
    }

    async fn serve_signed(&self, pair: &KeyPair, rules: &Value) {
        let text = rules.to_string();
        let comment = format!("Serenade rules {}", rules["serial"]);
        self.serve(&text, &sign(pair, &text, &comment)).await;
    }

    async fn look(&mut self) -> Result<Rules, FeedError> {
        self.now += Duration::from_mins(31);
        self.feed().look(Cause::Trouble, self.now).await
    }
}

#[tokio::test]
async fn signed_rules_are_used_now_and_after_a_restart() {
    let mut rig = Rig::new().await;
    assert_eq!(rig.feed().best_known(), Rules::built_in());
    rig.serve_signed(&rig.fixes, &rules(7)).await;
    let accepted = rig.look().await.unwrap();
    assert_eq!(accepted.client("visionos").unwrap().version, "9.99");
    assert_eq!(rig.feed().best_known(), accepted);
    rig.serve_signed(&rig.spare, &rules(8)).await;
    assert_eq!(rig.look().await.unwrap().serial, 8);
}

#[tokio::test]
async fn anything_else_is_ignored_and_the_last_good_rules_stay() {
    let mut rig = Rig::new().await;
    rig.serve_signed(&rig.fixes, &rules(7)).await;
    let good = rig.look().await.unwrap();

    let stranger = pair();
    for wrong in [&stranger, &rig.release] {
        rig.serve_signed(wrong, &rules(8)).await;
        let feed = rig.feed();
        rig.now += Duration::from_mins(31);
        let answer = feed.look(Cause::Trouble, rig.now).await;
        assert!(matches!(answer, Err(FeedError::WronglySigned)));
    }

    let text = rules(8).to_string();
    let signature = sign(&rig.fixes, &text, "Serenade rules 8");
    rig.serve(&text.replace("9.99", "6.66"), &signature).await;
    assert!(matches!(rig.look().await, Err(FeedError::WronglySigned)));

    let other_purpose = sign(&rig.spare, &text, "Serenade release 8");
    rig.serve(&text, &other_purpose).await;
    assert!(matches!(rig.look().await, Err(FeedError::WronglySigned)));

    let login = "<html>Welcome to our hotel</html>";
    rig.serve(login, login).await;
    assert!(matches!(rig.look().await, Err(FeedError::WronglySigned)));

    for old in [1, 7] {
        rig.serve_signed(&rig.fixes, &rules(old)).await;
        assert!(matches!(rig.look().await, Err(FeedError::NotNewer { .. })));
    }

    let mut foreign = rules(8);
    foreign["solver"]["files"] = json!([{
        "name": "core",
        "url": "https://evil.example/core.js",
        "sha256": "0".repeat(64),
    }]);
    rig.serve_signed(&rig.fixes, &foreign).await;
    assert!(matches!(rig.look().await, Err(FeedError::UnknownHost(_))));

    let mut needy = rules(8);
    needy["min_app"] = json!("99.0.0");
    rig.serve_signed(&rig.fixes, &needy).await;
    assert!(matches!(rig.look().await, Err(FeedError::Rules(_))));

    let mut large = rules(8);
    large["padding"] = json!("x".repeat(1 << 20));
    rig.serve_signed(&rig.fixes, &large).await;
    let answer = rig.look().await;
    assert!(matches!(answer, Err(FeedError::Net(NetError::TooLarge))));

    assert_eq!(rig.feed().best_known(), good);
}

#[tokio::test]
async fn it_asks_rarely_and_never_without_a_key() {
    let mut rig = Rig::new().await;
    rig.server.reset().await;
    assert!(matches!(rig.look().await, Err(FeedError::Net(_))));
    let soon = rig.now + Duration::from_mins(20);
    let answer = rig.feed().look(Cause::Trouble, soon).await;
    assert!(matches!(answer, Err(FeedError::NotYet)));
    let without = rig.feed_with(Keys::default());
    let later = rig.now + Duration::from_hours(48);
    let answer = without.look(Cause::NewDay, later).await;
    assert!(matches!(answer, Err(FeedError::NoKey)));
    assert_eq!(rig.server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_changed_file_on_the_disk_is_not_trusted() {
    let mut rig = Rig::new().await;
    rig.serve_signed(&rig.fixes, &rules(7)).await;
    rig.look().await.unwrap();
    let kept = rig.folder.path().join("rules").join("accepted.json");
    let text = fs::read_to_string(&kept).unwrap();
    fs::write(&kept, text.replace("9.99", "6.66")).unwrap();
    assert_eq!(rig.feed().best_known(), Rules::built_in());
}

#[test]
fn the_comment_names_app_purpose_and_serial() {
    assert_eq!(signed_as(&Rules::built_in()), "Serenade rules 1");
}
