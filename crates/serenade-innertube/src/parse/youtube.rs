use serde_json::Value;
use serenade_core::{
    VideoId,
    account::Marks,
    catalogue::{Continuation, Found, Item, Named, Shelf, Song, SongKind},
};

use super::{
    find_all,
    page::{block_name, list},
    text::{clock, cover, plain},
};
use crate::TubeError;

const VIDEO: &str = "videoRenderer";
const NOTHING_FOUND: [&str; 2] = ["backgroundPromoRenderer", "messageRenderer"];
const ALBUM_CHANNEL: &str = " - Topic";

pub fn youtube_search(answer: &Value) -> Result<Found, TubeError> {
    let sections = find_all(answer, "itemSectionRenderer");
    if sections.is_empty() && find_all(answer, "continuationItems").is_empty() {
        return Err(TubeError::Changed("the videos of the search are missing"));
    }
    let rows = || {
        sections
            .iter()
            .flat_map(|section| list(&section["contents"]))
    };
    let (videos, others): (Vec<_>, Vec<_>) = rows().partition(|row| row.get(VIDEO).is_some());
    let skipped = others.into_iter().map(block_name);
    Ok(Found {
        corrected: None,
        best: None,
        shelves: vec![Shelf {
            title: None,
            more: None,
            items: videos
                .into_iter()
                .filter_map(|row| video(&row[VIDEO]))
                .map(Item::Song)
                .collect(),
            next: next_page(answer),
        }],
        next: None,
        skipped: skipped
            .filter(|name| !NOTHING_FOUND.contains(&name.as_str()))
            .collect(),
    })
}

pub fn is_music(answer: &Value) -> Result<bool, TubeError> {
    let video = &answer["videoDetails"];
    if video.is_null() {
        return Err(TubeError::Changed("the details of the video are missing"));
    }
    Ok(video["musicVideoType"].is_string())
}

/// Live streams come without a length and are left out.
fn video(row: &Value) -> Option<Song> {
    let channel = plain(&row["ownerText"])?;
    let (artist, kind) = match channel.strip_suffix(ALBUM_CHANNEL) {
        Some(artist) => (artist.to_owned(), SongKind::Song),
        None => (channel, SongKind::Video),
    };
    Some(Song {
        id: VideoId::parse(row["videoId"].as_str()?)?,
        title: plain(&row["title"])?,
        artists: vec![Named {
            name: artist,
            page: None,
        }],
        album: None,
        duration: Some(clock(&plain(&row["lengthText"])?)?),
        cover: cover(&row["thumbnail"]),
        kind,
        explicit: false,
        playable: true,
        note: plain(&row["shortViewCountText"]),
        counterpart: None,
        marks: Marks::default(),
    })
}

/// The chips above the results hold tokens of the same kind, which start the search again.
fn next_page(answer: &Value) -> Option<Continuation> {
    let ends = find_all(answer, "continuationItemRenderer");
    let token = find_all(ends.last()?, "token").into_iter().next()?;
    Some(Continuation(token.as_str()?.to_owned()))
}
