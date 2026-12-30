use std::collections::BTreeMap;

use serde_json::Value;
use serenade_core::{
    PageId, PlaylistId, VideoId,
    catalogue::{Continuation, PageLink},
};
use serenade_innertube::{
    Place, Tube, parse,
    request::catalogue::{CHARTS, EXPLORE, HOME, MOODS, NEW_RELEASES, Question, SearchFilter},
};
use serenade_net::Net;
use serenade_testkit::save_fixture;
use tokio::runtime::Runtime;

use crate::Failure;

fn questions() -> Vec<(&'static str, Question)> {
    let page = |id: &str| {
        Question::Page(PageLink {
            id: PageId::parse(id).expect("the test pages have valid ids"),
            params: None,
        })
    };
    let search = |text: &str, filter| Question::Search {
        text: text.to_owned(),
        filter,
    };
    let song = VideoId::parse("gAjR4_CbPpQ").expect("the test song has a valid id");
    vec![
        ("home", Question::page(HOME)),
        ("explore", Question::page(EXPLORE)),
        ("charts", Question::page(CHARTS)),
        (
            "charts_de",
            Question::Charts {
                country: "DE".to_owned(),
            },
        ),
        ("moods", Question::page(MOODS)),
        ("new_releases", Question::page(NEW_RELEASES)),
        ("artist", page("UCRr1xG_2WIDs18a6cIiCxeA")),
        (
            "playlist",
            page("VLRDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs"),
        ),
        (
            "long_playlist",
            page("VLPLRBp0Fe2GpgnIh0AiYKh7o7HnYAej-5ph"),
        ),
        ("album", page("MPREb_7ltM34kr0mH")),
        (
            "album_playlist",
            page("VLOLAK5uy_mz6eafmqdRHSaR4IwG0ll6J6rgv0_ZpGw"),
        ),
        ("podcast", page("MPSPPLPNW_gerXa4Pc8S2qoUQc5e8Ir97RLuVW")),
        ("episode", page("MPEDGqPGXG5TlZw")),
        ("channel", page("UC_aEa8K-EOJ3D6gOs7HcyNg")),
        ("search", search("daft punk discovery", None)),
        ("search_misspelled", search("dfat pnuk discvery", None)),
        (
            "search_songs",
            search("daft punk", Some(SearchFilter::Songs)),
        ),
        (
            "search_videos",
            search("daft punk", Some(SearchFilter::Videos)),
        ),
        (
            "search_albums",
            search("daft punk", Some(SearchFilter::Albums)),
        ),
        (
            "search_artists",
            search("daft punk", Some(SearchFilter::Artists)),
        ),
        (
            "search_playlists",
            search("daft punk", Some(SearchFilter::Playlists)),
        ),
        (
            "search_podcasts",
            search("science", Some(SearchFilter::Podcasts)),
        ),
        (
            "search_episodes",
            search("science", Some(SearchFilter::Episodes)),
        ),
        (
            "search_nothing",
            search("qzxwvkjhqzxwvkjh", Some(SearchFilter::Albums)),
        ),
        (
            "search_youtube",
            search("daft punk", Some(SearchFilter::YouTube)),
        ),
        (
            "suggestions",
            Question::Suggestions {
                text: "daft".to_owned(),
            },
        ),
        (
            "up_next",
            Question::UpNext {
                list: song.radio(),
                song: Some(song),
            },
        ),
        (
            "up_next_playlist",
            Question::UpNext {
                song: None,
                list: PlaylistId::parse("RDCLAK5uy_kmPRjHDECIcuVwnKsx2Ng7fyNgFKWNJFs")
                    .expect("a valid playlist id"),
            },
        ),
    ]
}

pub fn record() -> Result<(), Failure> {
    let tube = Tube::new(Net::new()?, Place::default(), None);
    Runtime::new()?.block_on(async {
        let mut answers = BTreeMap::new();
        for (name, question) in questions() {
            answers.insert(name, ask(&tube, name, &question).await?);
        }
        for (name, question) in follow_ups(&answers)? {
            ask(&tube, name, &question).await?;
        }
        Ok(())
    })
}

async fn ask(tube: &Tube, name: &str, question: &Question) -> Result<Value, Failure> {
    let answer = tube.answer(question).await?;
    println!("{name:18} {:>7} bytes", save_fixture(name, &answer)?);
    Ok(answer)
}

fn follow_ups(
    answers: &BTreeMap<&'static str, Value>,
) -> Result<Vec<(&'static str, Question)>, Failure> {
    let page = |name| more(&answers[name]).map(Question::MoreOfPage);
    Ok(vec![
        (
            "mood",
            Question::Page(PageLink {
                id: PageId::fixed("FEmusic_moods_and_genres_category"),
                params: first_text(&answers["moods"], "params").map(str::to_owned),
            }),
        ),
        ("home_more", page("home")?),
        ("playlist_more", page("playlist")?),
        ("long_playlist_more", page("long_playlist")?),
        (
            "search_songs_more",
            Question::MoreOfSearch(more(&answers["search_songs"])?),
        ),
        (
            "search_youtube_more",
            Question::MoreFromYouTube(more_from_youtube(&answers["search_youtube"])?),
        ),
        (
            "up_next_more",
            Question::MoreUpNext(more(&answers["up_next"])?),
        ),
    ])
}

fn more_from_youtube(answer: &Value) -> Result<Continuation, Failure> {
    let mut found = parse::youtube_search(answer)?;
    let next = found.shelves.remove(0).next;
    Ok(next.ok_or("the answer has no next page")?)
}

fn more(answer: &Value) -> Result<Continuation, Failure> {
    let token = first_text(answer, "token")
        .or_else(|| first_text(answer, "continuation"))
        .ok_or("the answer has no continuation")?;
    Ok(Continuation(token.to_owned()))
}

fn first_text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    match value {
        Value::Object(fields) => fields.iter().find_map(|(name, inner)| {
            inner
                .as_str()
                .filter(|_| name == key)
                .or_else(|| first_text(inner, key))
        }),
        Value::Array(items) => items.iter().find_map(|item| first_text(item, key)),
        _ => None,
    }
}
