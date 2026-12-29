#![cfg(feature = "testing")]

use std::time::Duration;

use serde_json::json;
use serenade_net::{Call, Net, NetError};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, body_string, header, method, path, query_param},
};

async fn server_and_net() -> (MockServer, Net) {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    (server, net)
}

fn call(url: &str) -> Call {
    Call::get(url.parse().unwrap())
}

#[tokio::test]
async fn an_unlisted_host_is_never_contacted() {
    let (server, net) = server_and_net().await;
    let refused = net.send(call("https://telemetry.example/ping")).await;
    assert!(matches!(refused, Err(NetError::HostRefused(host)) if host == "telemetry.example"));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn method_headers_query_and_body_arrive() {
    let (server, net) = server_and_net().await;
    Mock::given(method("POST"))
        .and(path("/music.youtube.com/youtubei/v1/browse"))
        .and(query_param("prettyPrint", "false"))
        .and(header("x-origin", "https://music.youtube.com"))
        .and(body_json(json!({"browseId": "FEmusic_home"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"ok": true})))
        .expect(1)
        .mount(&server)
        .await;
    let url = "https://music.youtube.com/youtubei/v1/browse?prettyPrint=false";
    let call = Call::post_json(url.parse().unwrap(), &json!({"browseId": "FEmusic_home"}))
        .header("x-origin", "https://music.youtube.com")
        .unwrap();
    assert_eq!(
        net.send(call).await.unwrap().json().unwrap(),
        json!({"ok": true})
    );
}

#[tokio::test]
async fn a_form_arrives_escaped() {
    let (server, net) = server_and_net().await;
    Mock::given(method("POST"))
        .and(header("content-type", "application/x-www-form-urlencoded"))
        .and(body_string("track%5B0%5D=Caf%C3%A9+%26+Bar&sk=key"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let url = "https://ws.audioscrobbler.com/2.0/".parse().unwrap();
    let fields = [("track[0]", "Café & Bar"), ("sk", "key")];
    net.send(Call::post_form(url, fields)).await.unwrap();
}

#[tokio::test]
async fn a_refusal_is_read_only_on_request() {
    let (server, net) = server_and_net().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(403).set_body_string("why"))
        .mount(&server)
        .await;
    let url = "https://ws.audioscrobbler.com/2.0/";
    let refused = net.send(call(url)).await;
    assert!(matches!(refused, Err(NetError::Status(403))));
    let answer = net.send(call(url).with_refusals()).await.unwrap();
    assert_eq!(answer.text().unwrap(), "why");
}

#[tokio::test]
async fn a_passing_server_error_is_tried_again() {
    let (server, net) = server_and_net().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("sound"))
        .expect(1)
        .mount(&server)
        .await;
    let answer = net.send(call("https://lrclib.net/api/get")).await.unwrap();
    assert_eq!(answer.text().unwrap(), "sound");
}

#[tokio::test]
async fn a_call_marked_as_single_is_not_repeated() {
    let (server, net) = server_and_net().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(503))
        .expect(1)
        .mount(&server)
        .await;
    let answer = net
        .send(call("https://s.youtube.com/api/stats/playback").only_once())
        .await;
    assert!(matches!(answer, Err(NetError::Status(503))));
}

#[tokio::test]
async fn refusals_are_reported_at_once() {
    let (server, net) = server_and_net().await;
    Mock::given(path("/www.youtube.com/limited"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "90"))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/www.youtube.com/forbidden"))
        .respond_with(ResponseTemplate::new(403))
        .expect(1)
        .mount(&server)
        .await;
    let limited = net.send(call("https://www.youtube.com/limited")).await;
    let ninety = Some(Duration::from_secs(90));
    assert!(matches!(limited, Err(NetError::RateLimited { retry_after }) if retry_after == ninety));
    let forbidden = net.send(call("https://www.youtube.com/forbidden")).await;
    assert!(matches!(forbidden, Err(NetError::Status(403))));
}

#[tokio::test]
async fn a_redirect_to_an_unlisted_host_is_not_followed() {
    let (server, net) = server_and_net().await;
    Mock::given(path("/github.com/release"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "https://evil.example/"))
        .mount(&server)
        .await;
    let answer = net.send(call("https://github.com/release")).await;
    assert!(matches!(answer, Err(NetError::Status(302))));
}

#[tokio::test]
async fn errors_never_show_the_address() {
    let nobody_listens = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let net = Net::with_stand_in(nobody_listens).unwrap();
    let error = net
        .send(call("https://r1.googlevideo.com/videoplayback?ip=planted-secret").only_once())
        .await
        .err()
        .unwrap();
    assert!(!format!("{error} {error:?}").contains("planted-secret"));
}
