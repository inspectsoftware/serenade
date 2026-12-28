use std::{sync::Arc, time::Instant};

use serenade_core::{
    PageId, VideoId,
    catalogue::{Item, Page, PageLink, Shelf, Song},
    link::{self, Pasted},
    provider::Purpose,
};
use serenade_innertube::{
    Place, Tube, TubeError, covers,
    request::catalogue::{CHARTS, EXPLORE, HOME, MOODS, NEW_RELEASES, SearchFilter},
};
use serenade_net::Net;
use serenade_store::CoverStore;

use super::{NORMAL_ITAGS, TEST_SONG, load_all, report, verdict};
use crate::Failure;

const PAGES: [(&str, &str); 11] = [
    ("home", HOME),
    ("explore", EXPLORE),
    ("charts", CHARTS),
    ("moods", MOODS),
    ("new releases", NEW_RELEASES),
    ("artist", "UCRr1xG_2WIDs18a6cIiCxeA"),
    ("album", "MPREb_7ltM34kr0mH"),
    ("playlist", "VLPLRBp0Fe2GpgnIh0AiYKh7o7HnYAej-5ph"),
    ("podcast", "MPSPPLPNW_gerXa4Pc8S2qoUQc5e8Ir97RLuVW"),
    ("episode", "MPEDGqPGXG5TlZw"),
    ("channel", "UC_aEa8K-EOJ3D6gOs7HcyNg"),
];

const LISTS: [(&str, &str); 2] = [
    ("whole album", "MPREb_7ltM34kr0mH"),
    ("whole playlist", "VLPLRBp0Fe2GpgnIh0AiYKh7o7HnYAej-5ph"),
];

const FILTERS: [SearchFilter; 7] = [
    SearchFilter::Songs,
    SearchFilter::Videos,
    SearchFilter::Albums,
    SearchFilter::Artists,
    SearchFilter::Playlists,
    SearchFilter::Podcasts,
    SearchFilter::Episodes,
];

pub async fn ask(net: Net) -> Result<(), Failure> {
    let tube = Tube::new(net, Place::default(), None);
    let mut failed = 0;
    for (name, id) in PAGES {
        failed += usize::from(!report(name, open(&tube, id).await));
    }
    for (name, id) in LISTS {
        failed += usize::from(!report(name, whole_list(&tube, id).await));
    }
    failed += usize::from(!report("search", search(&tube).await));
    failed += usize::from(!report("suggestions", suggest(&tube).await));
    failed += usize::from(!report("up next", up_next(&tube).await));
    failed += usize::from(!report("pasted name", pasted_name(&tube).await));
    failed += usize::from(!report("cover", cover(&tube).await));
    failed += usize::from(!report("stream", stream(&tube).await));
    verdict(failed)
}

fn link(id: &str) -> Result<PageLink, Failure> {
    Ok(PageLink {
        id: PageId::parse(id).ok_or("the page id is wrong")?,
        params: None,
    })
}

pub async fn whole_list(tube: &Tube, id: &str) -> Result<String, Failure> {
    let started = Instant::now();
    let list = tube.whole_list(&link(id)?).await?;
    let took = started.elapsed().as_millis();
    let hidden = list.hidden.map(|hidden| format!("{hidden} hidden"));
    let hidden = hidden.unwrap_or_else(|| "maybe not all".to_owned());
    Ok(format!(
        "{took:>4} ms  {} songs, {hidden}",
        list.songs.len()
    ))
}

async fn open(tube: &Tube, id: &str) -> Result<String, Failure> {
    let link = link(id)?;
    let started = Instant::now();
    let page = tube.page(&link).await?;
    let took = started.elapsed().as_millis();
    let more = match next_of(&page) {
        Some(next) => count(&tube.more_of_page(next).await?.shelves),
        None => 0,
    };
    let items = count(&page.shelves);
    if items == 0 {
        return Err("the page is empty".into());
    }
    let title = page.header.map(|header| header.title);
    let unknown = match page.skipped.as_slice() {
        [] => String::new(),
        names => format!("  unknown: {}", names.join(", ")),
    };
    Ok(format!(
        "{took:>4} ms  {:>2} shelves  {items:>3} items  {more:>3} more  {}{unknown}",
        page.shelves.len(),
        title.unwrap_or_default()
    ))
}

pub fn next_of(page: &Page) -> Option<serenade_core::catalogue::Continuation> {
    let of_shelf = page.shelves.iter().find_map(|shelf| shelf.next.clone());
    of_shelf.or_else(|| page.next.clone())
}

pub fn count(shelves: &[Shelf]) -> usize {
    shelves.iter().map(|shelf| shelf.items.len()).sum()
}

async fn search(tube: &Tube) -> Result<String, Failure> {
    let all = tube.search("daft punk discovery", None).await?;
    let best = all.best.ok_or("no best result")?;
    let mut counts = Vec::new();
    for filter in FILTERS {
        let found = tube.search("science", Some(filter)).await?;
        counts.push(format!("{filter:?} {}", count(&found.shelves)));
    }
    Ok(format!("best: {}; {}", title(&best), counts.join(", ")))
}

fn title(item: &Item) -> &str {
    match item {
        Item::Song(song) => &song.title,
        Item::Collection(collection) => &collection.title,
        Item::Category(category) => &category.title,
    }
}

async fn suggest(tube: &Tube) -> Result<String, Failure> {
    let suggestions = tube.suggestions("daft").await?;
    Ok(suggestions.texts.join(", "))
}

fn test_song() -> Result<VideoId, Failure> {
    VideoId::parse(TEST_SONG).ok_or_else(|| "the test song has a wrong id".into())
}

async fn up_next(tube: &Tube) -> Result<String, Failure> {
    let song = test_song()?;
    let list = song.radio();
    let first = tube.up_next(Some(song), list).await?;
    let next = first.next.ok_or("the radio has no end that continues")?;
    let more = tube.more_up_next(next).await?;
    Ok(format!(
        "{} songs, {} more, lyrics {}",
        first.songs.len(),
        more.songs.len(),
        first.lyrics.is_some()
    ))
}

async fn pasted_name(tube: &Tube) -> Result<String, Failure> {
    let Pasted::Channel(address) = link::read("https://www.youtube.com/@DaftPunk") else {
        return Err("the link was not understood".into());
    };
    Ok(format!("opens {}", tube.channel(&address).await?.id))
}

async fn first_song(tube: &Tube) -> Result<Song, Failure> {
    let found = tube.search("daft punk", Some(SearchFilter::Songs)).await?;
    let items = found.shelves.into_iter().flat_map(|shelf| shelf.items);
    let songs = items.filter_map(|item| match item {
        Item::Song(song) => Some(song),
        _ => None,
    });
    songs
        .into_iter()
        .next()
        .ok_or_else(|| "no song found".into())
}

async fn cover(tube: &Tube) -> Result<String, Failure> {
    let song = first_song(tube).await?;
    let cover = song.cover.ok_or("the song has no cover")?;
    let folder = tempfile::tempdir()?;
    let covers = Arc::new(CoverStore::new(
        folder.path().join("covers"),
        folder.path().join("saved"),
    ));
    let picture = covers::load(tube.net(), &covers, &cover, 544).await?;
    Ok(format!("{} bytes", picture.len()))
}

async fn stream(tube: &Tube) -> Result<String, Failure> {
    let song = first_song(tube).await?;
    let rules = tube.rules();
    let client = rules.guest_client();
    let player = tube.guest_player(client, &song.id, Purpose::Play).await?;
    let format = NORMAL_ITAGS
        .iter()
        .find_map(|itag| player.format(*itag))
        .ok_or(TubeError::Changed("the player offers no known sound"))?;
    let total = format.length.ok_or("the stream has no length")?;
    let loaded = load_all(tube.net(), &format.url.unlock(None, None), total).await;
    let summary = format!(
        "{}: itag {}, {:?}, loudness {:?} dB, HLS {}, {loaded}",
        song.title,
        format.itag,
        player.duration.unwrap_or_default(),
        format.loudness_db,
        player.hls_url.is_some(),
    );
    if loaded.starts_with("STOPS") {
        return Err(summary.into());
    }
    Ok(summary)
}
