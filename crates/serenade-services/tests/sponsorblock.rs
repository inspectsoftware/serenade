use std::time::Duration;

use serde_json::{Value, json};
use serenade_core::{VideoId, cuts::Part};
use serenade_net::{Net, NetError};
use serenade_services::SponsorBlock;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path, query_param},
};

const VIDEO: &str = "kJQP7kiw5Fk";
const START_OF_ITS_HASH: &str = "f1d9e";

fn segment(category: &str, action: &str, at: [f64; 2], length: f64) -> Value {
    json!({
        "category": category, "actionType": action, "segment": at, "UUID": "1",
        "videoDuration": length, "locked": 0, "votes": 3, "description": "",
    })
}

fn seconds(seconds: f64) -> Duration {
    Duration::from_secs_f64(seconds)
}

async fn service(answer: ResponseTemplate) -> (MockServer, SponsorBlock) {
    let server = MockServer::start().await;
    let net = Net::with_stand_in(*server.address()).unwrap();
    let place = format!("/sponsor.ajay.app/api/skipSegments/{START_OF_ITS_HASH}");
    Mock::given(method("GET"))
        .and(path(place))
        .and(query_param("service", "YouTube"))
        .and(query_param("categories", "[\"music_offtopic\"]"))
        .and(query_param("actionTypes", "[\"skip\"]"))
        .respond_with(answer)
        .mount(&server)
        .await;
    (server, SponsorBlock::new(net))
}

#[tokio::test]
async fn only_the_start_of_a_hash_is_shown_and_the_video_is_picked_here() {
    let other = json!({ "videoID": "aaaaaaaaaaa", "segments": [
        segment("music_offtopic", "skip", [3.0, 4.0], 100.0),
    ]});
    let wanted = json!({ "videoID": VIDEO, "segments": [
        segment("music_offtopic", "skip", [0.0, 21.8], 281.5),
        segment("music_offtopic", "skip", [249.5, 281.5], 0.0),
        segment("music_offtopic", "mute", [100.0, 110.0], 281.5),
        segment("sponsor", "skip", [120.0, 130.0], 281.5),
        segment("music_offtopic", "skip", [-5.0, 9.0], 281.5),
    ]});
    let answer = ResponseTemplate::new(200).set_body_json(json!([other, wanted]));
    let (server, service) = service(answer).await;
    let video = VideoId::parse(VIDEO).unwrap();
    let parts = service.parts_without_music(&video).await.unwrap();
    let wanted = [
        Part {
            at: seconds(0.0)..seconds(21.8),
            video_length: Some(seconds(281.5)),
        },
        Part {
            at: seconds(249.5)..seconds(281.5),
            video_length: None,
        },
    ];
    assert_eq!(*parts, wanted);
    service.parts_without_music(&video).await.unwrap();
    let asked = server.received_requests().await.unwrap();
    assert_eq!(asked.len(), 1);
    assert!(!format!("{:?}", asked[0]).contains(VIDEO));
}

#[tokio::test]
async fn a_video_nobody_marked_has_no_parts() {
    for answer in [
        ResponseTemplate::new(404),
        ResponseTemplate::new(200).set_body_json(json!([])),
    ] {
        let (_server, service) = service(answer).await;
        let video = VideoId::parse(VIDEO).unwrap();
        let parts = service.parts_without_music(&video).await.unwrap();
        assert!(parts.is_empty());
    }
}

#[tokio::test]
async fn after_trouble_the_service_is_left_alone_for_a_while() {
    for answer in [
        ResponseTemplate::new(503),
        ResponseTemplate::new(429),
        ResponseTemplate::new(200).set_body_string("<html>"),
    ] {
        let (server, service) = service(answer).await;
        let video = VideoId::parse(VIDEO).unwrap();
        assert!(service.parts_without_music(&video).await.is_err());
        let again = service.parts_without_music(&video).await;
        assert!(matches!(again, Err(NetError::RateLimited { .. })));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
