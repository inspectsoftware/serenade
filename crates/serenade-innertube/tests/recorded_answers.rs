mod outline;

use insta::assert_snapshot;
use serde_json::json;
use serenade_core::PageId;
use serenade_innertube::{TubeError, parse};
use serenade_testkit::{fixture, fixture_names};

const ALBUM: &str = "MPREb_7ltM34kr0mH";

fn page(name: &str, id: Option<&str>) -> String {
    let id = id.map(|id| PageId::parse(id).unwrap());
    outline::page(&parse::page(&fixture(name), id.as_ref()).unwrap())
}

fn outlined(name: &str) -> String {
    let answer = fixture(name);
    match name {
        "suggestions" => outline::suggestions(&parse::suggestions(&answer).unwrap()),
        "album" => page(name, Some(ALBUM)),
        "podcast" => page(name, Some("MPSPPLPNW_gerXa4Pc8S2qoUQc5e8Ir97RLuVW")),
        "episode" => page(name, Some("MPEDGqPGXG5TlZw")),
        _ if name.starts_with("search_youtube") => {
            outline::found(&parse::youtube_search(&answer).unwrap())
        }
        _ if name.starts_with("search") => outline::found(&parse::search(&answer).unwrap()),
        _ if name.starts_with("up_next") => outline::up_next(&parse::up_next(&answer).unwrap()),
        _ => page(name, None),
    }
}

#[test]
fn every_recorded_answer_reads_as_before() {
    for name in fixture_names() {
        assert_snapshot!(name.clone(), outlined(&name));
    }
}

#[test]
fn nothing_in_the_recorded_answers_is_unknown() {
    let unknown: Vec<_> = fixture_names()
        .into_iter()
        .filter(|name| outlined(name).contains("\nskipped: "))
        .collect();
    assert_eq!(unknown, Vec::<String>::new());
}

#[test]
fn album_songs_are_paired_with_their_audio() {
    let read = |name| parse::page(&fixture(name), PageId::parse(ALBUM).as_ref()).unwrap();
    let (mut album, playlist) = (read("album"), read("album_playlist"));
    assert!(parse::has_videos(&album));
    parse::prefer_songs(&mut album, &playlist);
    assert!(!parse::has_videos(&album));
    assert_snapshot!("album_with_audio", outline::page(&album));
}

#[test]
fn a_missing_page_is_not_a_changed_one() {
    let missing = json!({"microformat": {"microformatDataRenderer": {"noindex": true}}});
    assert!(matches!(
        parse::page(&missing, None),
        Err(TubeError::NotFound)
    ));
}

#[test]
fn an_unknown_block_is_skipped_and_counted() {
    let mut answer = fixture("explore");
    let sections = &mut answer["contents"]["singleColumnBrowseResultsRenderer"]["tabs"][0]["tabRenderer"]
        ["content"]["sectionListRenderer"]["contents"];
    let before = parse::page(&fixture("explore"), None).unwrap();
    let list = sections.as_array_mut().unwrap();
    list.insert(0, json!({"brandNewShelfRenderer": {"contents": []}}));
    list.insert(1, json!("not even a block"));
    let after = parse::page(&answer, None).unwrap();
    assert_eq!(after.skipped, ["brandNewShelfRenderer", "no block"]);
    assert_eq!(after.shelves, before.shelves);
}

#[test]
fn a_page_without_its_main_block_has_changed() {
    let renamed = json!({"responseContext": {}, "contents": {"brandNewResultsRenderer": {}}});
    for answer in [json!({}), json!([]), renamed] {
        let is_change = |error| matches!(error, TubeError::Changed(_));
        assert!(is_change(parse::page(&answer, None).unwrap_err()));
        assert!(is_change(parse::search(&answer).unwrap_err()));
        assert!(is_change(parse::youtube_search(&answer).unwrap_err()));
        assert!(is_change(parse::up_next(&answer).unwrap_err()));
    }
    assert!(parse::suggestions(&json!({})).is_err());
}

#[test]
fn a_search_without_results_is_empty() {
    let found = parse::search(&fixture("search_nothing")).unwrap();
    assert!(found.best.is_none() && found.shelves.is_empty());
}
