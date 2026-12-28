use serde_json::json;
use serenade_core::{Cookie, SecretUrl, Token, VideoId};
use serenade_innertube::{CookieJar, Place, Session, Tube, history, parse};
use serenade_net::Net;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, header, header_exists, method, path, query_param},
};

fn session() -> Session {
    Session::new(CookieJar::new(vec![Cookie {
        name: "SAPISID".into(),
        value: Token::new("planted-secret"),
        domain: ".youtube.com".into(),
        path: "/".into(),
    }]))
}

async fn server_and_tube(session: Session) -> (MockServer, Tube) {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    (server, Tube::new(net, Place::default(), Some(session)))
}

#[tokio::test]
async fn the_player_request_is_signed_and_carries_the_timestamp() {
    let (server, tube) = server_and_tube(session()).await;
    Mock::given(method("POST"))
        .and(path("/music.youtube.com/youtubei/v1/player"))
        .and(header("cookie", "SAPISID=planted-secret"))
        .and(header("x-goog-authuser", "0"))
        .and(header("x-origin", "https://music.youtube.com"))
        .and(header("x-youtube-client-name", "67"))
        .and(header_exists("authorization"))
        .and(body_partial_json(json!({
            "videoId": "gAjR4_CbPpQ",
            "context": {"client": {"clientName": "WEB_REMIX", "hl": "en"}},
            "playbackContext": {"contentPlaybackContext": {"signatureTimestamp": 20732}},
        })))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"playabilityStatus": {"status": "OK"}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
    let answer = tube.account_player(&song, 20732).await.unwrap();
    assert_eq!(answer.status, "OK");
}

#[tokio::test]
async fn a_brand_channel_is_named_in_the_request() {
    let (server, tube) = server_and_tube(session().as_channel(1, Some("1234".into()))).await;
    Mock::given(path("/music.youtube.com/youtubei/v1/account/account_menu"))
        .and(header("x-goog-authuser", "1"))
        .and(header("x-goog-pageid", "1234"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"multiPageMenuRenderer": {}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let menu = tube.account_menu().await.unwrap();
    assert!(!parse::is_signed_in(&menu).unwrap());
}

#[tokio::test]
async fn a_play_is_recorded_once_on_its_own_host() {
    let (server, tube) = server_and_tube(session()).await;
    Mock::given(method("GET"))
        .and(path("/s.youtube.com/api/stats/playback"))
        .and(query_param("docid", "gAjR4_CbPpQ"))
        .and(query_param("ver", "2"))
        .and(query_param("c", "WEB_REMIX"))
        .and(header("cookie", "SAPISID=planted-secret"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    let url = SecretUrl::new(
        "https://s.youtube.com/api/stats/playback?docid=gAjR4_CbPpQ"
            .parse()
            .unwrap(),
    );
    history::record(&tube, &url).await.unwrap();
}

#[test]
fn a_session_never_prints_its_cookies() {
    assert!(!format!("{:?}", session()).contains("planted-secret"));
}
