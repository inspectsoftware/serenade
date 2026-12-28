use std::{path::Path, sync::Arc, time::Duration};

use serde_json::{Value, json};
use serenade_core::{
    Cookie, Token, VideoId,
    account::{Marks, Opinion, Tier, Wish},
    catalogue::{Song, SongKind},
};
use serenade_innertube::{Place, SolverKeeper, Tube};
use serenade_net::Net;
use serenade_services::{AccountNews, Accounts, AccountsView, SignInError};
use serenade_store::{Secrets, Store};
use tempfile::TempDir;
use tokio::sync::mpsc::UnboundedReceiver;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{header, path},
};

const API: &str = "/music.youtube.com/youtubei/v1";
const PATIENCE: Duration = Duration::from_secs(20);
const SHORT_WHILE: Duration = Duration::from_millis(150);

struct Rig {
    server: MockServer,
    folder: TempDir,
    store: Store,
}

fn cookies(value: &str) -> Vec<Cookie> {
    vec![Cookie {
        name: "SAPISID".into(),
        value: Token::new(value),
        domain: ".youtube.com".into(),
        path: "/".into(),
    }]
}

fn channel(key: &str, is_selected: bool) -> Value {
    json!({"accountItem": {
        "accountName": {"simpleText": key},
        "channelHandle": {"simpleText": format!("@{key}")},
        "isSelected": is_selected,
        "serviceEndpoint": {"tokens": [{"datasyncIdToken": {"datasyncIdToken": key}}]},
    }})
}

fn song() -> Song {
    Song {
        id: VideoId::parse("gAjR4_CbPpQ").unwrap(),
        title: "Song".into(),
        artists: Vec::new(),
        album: None,
        duration: None,
        cover: None,
        kind: SongKind::Song,
        explicit: false,
        playable: true,
        note: None,
        counterpart: None,
        marks: Marks::default(),
    }
}

impl Rig {
    async fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let (store, _) = Store::open(&folder.path().join("serenade.db")).unwrap();
        let server = MockServer::start().await;
        let rig = Self {
            server,
            folder,
            store,
        };
        rig.answer(
            "/accounts.youtube.com/RotateCookies",
            ResponseTemplate::new(200),
        )
        .await;
        rig
    }

    async fn answer(&self, to: &str, answer: ResponseTemplate) {
        let mock = Mock::given(path(to)).respond_with(answer);
        mock.mount(&self.server).await;
    }

    async fn channels(&self, cookie: &str, channels: &[Value]) {
        Mock::given(path(format!("{API}/account/accounts_list")))
            .and(header("cookie", format!("SAPISID={cookie}").as_str()))
            .respond_with(ResponseTemplate::new(200).set_body_json(channels))
            .mount(&self.server)
            .await;
    }

    fn secrets(&self) -> &Path {
        self.folder.path()
    }

    async fn open(&self) -> (Accounts, UnboundedReceiver<AccountNews>) {
        let net = Net::with_stand_in(*self.server.address()).unwrap();
        let solver = SolverKeeper::new(net.clone(), self.folder.path().join("solver"));
        let tube = Arc::new(Tube::new(net, Place::default(), None));
        let secrets = Secrets::new(self.secrets().to_owned());
        Accounts::open(tube, self.store.clone(), secrets, Arc::new(solver))
            .await
            .unwrap()
    }

    async fn sent(&self, to: &str) -> usize {
        let requests = self.server.received_requests().await.unwrap();
        requests
            .iter()
            .filter(|it| it.url.path().ends_with(to))
            .count()
    }

    async fn arrives(&self, to: &str) {
        let arrives = async {
            while self.sent(to).await == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(PATIENCE, arrives).await.expect(to);
    }
}

async fn shows(accounts: &Accounts, wanted: impl FnMut(&AccountsView) -> bool) {
    let mut view = accounts.view();
    let shown = tokio::time::timeout(PATIENCE, view.wait_for(wanted)).await;
    assert!(
        shown.is_ok(),
        "the accounts do not become what was expected"
    );
}

fn names(accounts: &Accounts) -> Vec<String> {
    let view = accounts.view().borrow().clone();
    let accounts = view.accounts.iter();
    accounts
        .map(|account| account.channel.name.clone())
        .collect()
}

fn listens(accounts: &Accounts) -> Option<String> {
    let view = accounts.view().borrow().clone();
    Some(view.signed_in()?.channel.name.clone())
}

#[tokio::test]
async fn a_sign_in_brings_its_channels_and_outlives_a_restart() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", false), channel("b", true)])
        .await;
    let (accounts, _news) = rig.open().await;
    assert_eq!(listens(&accounts), None);
    let guest = accounts.add(Vec::new(), 0).await;
    assert!(matches!(guest, Err(SignInError::NotSignedIn)));
    accounts.add(cookies("one"), 0).await.unwrap();
    assert_eq!(names(&accounts), ["a", "b"]);
    assert_eq!(listens(&accounts).as_deref(), Some("b"));
    drop(accounts);

    let (accounts, _news) = rig.open().await;
    assert_eq!(listens(&accounts).as_deref(), Some("b"));
    let first = accounts.view().borrow().accounts[0].id;
    accounts.switch(Some(first)).await;
    assert_eq!(listens(&accounts).as_deref(), Some("a"));
    accounts.switch(None).await;
    assert_eq!(listens(&accounts), None);
}

#[tokio::test]
async fn a_sign_in_is_not_renewed_again_at_every_start() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    drop(accounts);
    for _ in 0..3 {
        let (accounts, _news) = rig.open().await;
        tokio::time::sleep(SHORT_WHILE).await;
        assert_eq!(listens(&accounts).as_deref(), Some("a"));
    }
    assert_eq!(rig.sent("RotateCookies").await, 0);
}

#[tokio::test]
async fn signing_in_again_goes_on_where_the_old_sign_in_ended() {
    let rig = Rig::new().await;
    for (cookie, name) in [("one", "a"), ("fresh", "a"), ("other", "z")] {
        rig.channels(cookie, &[channel(name, true)]).await;
    }
    rig.answer(&format!("{API}/like/like"), ResponseTemplate::new(401))
        .await;
    let (accounts, mut news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    accounts.rate(&song(), Opinion::Liked);
    shows(&accounts, |view| view.accounts[0].is_over).await;
    let ended = tokio::time::timeout(PATIENCE, news.recv()).await.unwrap();
    assert!(
        matches!(ended, Some(AccountNews::SignInEnded(account)) if account.channel.name == "a")
    );
    assert_eq!(listens(&accounts), None);
    assert!(!rig.secrets().join("login-1").exists());

    accounts.add(cookies("other"), 0).await.unwrap();
    assert_eq!(names(&accounts), ["a", "z"]);
    let view = accounts.view().borrow().clone();
    assert!(view.accounts[0].is_over && !view.accounts[1].is_over);
    let waiting = rig.store.wishes_of(view.accounts[0].id).await.unwrap();
    assert_eq!(waiting.len(), 1);

    accounts.add(cookies("fresh"), 0).await.unwrap();
    assert_eq!(names(&accounts), ["a", "z"]);
    assert_eq!(listens(&accounts).as_deref(), Some("a"));
    let known = accounts.view().borrow().standing.known_opinion(&song().id);
    assert_eq!(known, Some(Opinion::Liked));
}

#[tokio::test]
async fn cookies_that_cannot_be_read_any_more_end_the_sign_in() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    drop(accounts);
    std::fs::write(rig.secrets().join("login-1"), b"from another computer").unwrap();
    let (accounts, _news) = rig.open().await;
    assert_eq!((names(&accounts).len(), listens(&accounts)), (1, None));
}

#[tokio::test]
async fn cookies_go_with_the_last_channel_of_a_sign_in() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true), channel("b", false)])
        .await;
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    let ids: Vec<_> = accounts
        .view()
        .borrow()
        .accounts
        .iter()
        .map(|it| it.id)
        .collect();
    accounts.remove(ids[0]).await.unwrap();
    assert_eq!(
        (names(&accounts), listens(&accounts)),
        (vec!["b".into()], None)
    );
    assert!(rig.secrets().join("login-1").exists());
    accounts.remove(ids[1]).await.unwrap();
    assert!(names(&accounts).is_empty());
    assert!(!rig.secrets().join("login-1").exists());
}

#[tokio::test]
async fn many_presses_send_the_last_wish_once() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    for way in ["like/like", "like/dislike", "like/removelike"] {
        let done = ResponseTemplate::new(200).set_body_json(json!({}));
        rig.answer(&format!("{API}/{way}"), done).await;
    }
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    for opinion in [
        Opinion::Liked,
        Opinion::Neutral,
        Opinion::Liked,
        Opinion::Disliked,
    ] {
        accounts.rate(&song(), opinion);
    }
    assert!(accounts.dislikes(&song().id));
    rig.arrives("like/dislike").await;
    let account = accounts.listening().unwrap();
    while !rig.store.wishes_of(account).await.unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(rig.sent("like/dislike").await, 1);
    assert_eq!(
        rig.sent("like/like").await + rig.sent("like/removelike").await,
        0
    );
    let kept = rig.store.opinions_of(account).await.unwrap();
    assert_eq!(kept, [(song().id, Opinion::Disliked)]);
}

#[tokio::test]
async fn a_change_waits_while_youtube_is_away_and_ends_when_it_is_refused() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    rig.answer(&format!("{API}/like/like"), ResponseTemplate::new(503))
        .await;
    let refused = ResponseTemplate::new(200).set_body_json(json!({"feedbackResponses": [{}]}));
    rig.answer(&format!("{API}/feedback"), refused).await;
    let (accounts, mut news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    accounts.rate(&song(), Opinion::Liked);
    rig.arrives("like/like").await;
    let keep = Wish::Keep {
        song: song().id,
        is_kept: true,
        token: "token".into(),
    };
    accounts.wish(keep.clone());
    let told = tokio::time::timeout(PATIENCE, news.recv()).await.unwrap();
    assert_eq!(told, Some(AccountNews::NotDone(keep)));
    let account = accounts.listening().unwrap();
    let waiting = rig.store.wishes_of(account).await.unwrap();
    assert!(matches!(&waiting[..], [Wish::Opinion { .. }]));
}

#[tokio::test]
async fn a_play_goes_to_the_account_it_started_with() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    let player = json!({
        "playabilityStatus": {"status": "OK"},
        "playbackTracking": {"videostatsPlaybackUrl": {
            "baseUrl": "https://s.youtube.com/api/stats/playback?docid=x",
        }},
    });
    rig.answer(
        &format!("{API}/player"),
        ResponseTemplate::new(200).set_body_json(player),
    )
    .await;
    rig.answer(
        "/s.youtube.com/api/stats/playback",
        ResponseTemplate::new(204),
    )
    .await;
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    let account = accounts.listening();
    accounts.switch(None).await;
    accounts.keep_play(None, Arc::new(song()));
    accounts.keep_play(account, Arc::new(song()));
    rig.arrives("stats/playback").await;
    assert_eq!(rig.store.local_history().await.unwrap().len(), 1);
}

#[tokio::test]
async fn likes_without_an_account_stay_on_this_computer() {
    let rig = Rig::new().await;
    let (accounts, _news) = rig.open().await;
    accounts.rate(&song(), Opinion::Liked);
    assert_eq!(rig.store.local_likes().await.unwrap(), [song()]);
    drop(accounts);
    let (accounts, _news) = rig.open().await;
    let opinion = |accounts: &Accounts| accounts.view().borrow().standing.opinion_of(&song());
    assert_eq!(opinion(&accounts), Opinion::Liked);
    accounts.rate(&song(), Opinion::Neutral);
    assert_eq!(opinion(&accounts), Opinion::Neutral);
    assert!(rig.store.local_likes().await.unwrap().is_empty());
}

#[tokio::test]
async fn the_kind_of_account_is_found_out_after_the_sign_in() {
    let rig = Rig::new().await;
    rig.channels("one", &[channel("a", true)]).await;
    let sound = json!({
        "playabilityStatus": {"status": "OK"},
        "streamingData": {"adaptiveFormats": [{
            "itag": 774, "mimeType": "audio/webm", "bitrate": 1,
            "url": "https://r1.googlevideo.com/v",
        }]},
    });
    rig.answer(
        &format!("{API}/player"),
        ResponseTemplate::new(200).set_body_json(sound),
    )
    .await;
    let (accounts, _news) = rig.open().await;
    accounts.add(cookies("one"), 0).await.unwrap();
    shows(&accounts, |view| view.accounts[0].tier == Tier::Premium).await;
    rig.arrives("iframe_api").await;
}
