use std::{fs, path::Path, time::Instant};

use serde_json::Value;
use serenade_core::{
    account::Marks,
    catalogue::{CollectionKind, Item, Page, Song},
};
use serenade_innertube::{
    Tube, parse,
    request::catalogue::{
        FOLLOWED, HISTORY, HOME, OWN_ALBUMS, OWN_ARTISTS, OWN_PLAYLISTS, OWN_PODCASTS, OWN_SONGS,
        Question, SearchFilter, UPLOADED_ALBUMS, UPLOADED_ARTISTS, UPLOADED_SONGS,
    },
};

use super::{browse, report, verdict};
use crate::Failure;

const PAGES: [(&str, &str); 13] = [
    ("home", HOME),
    ("playlists", OWN_PLAYLISTS),
    ("songs", OWN_SONGS),
    ("albums", OWN_ALBUMS),
    ("artists", OWN_ARTISTS),
    ("followed", FOLLOWED),
    ("podcasts", OWN_PODCASTS),
    ("uploaded songs", UPLOADED_SONGS),
    ("uploaded albums", UPLOADED_ALBUMS),
    ("uploaded artist", UPLOADED_ARTISTS),
    ("history", HISTORY),
    ("liked music", "VLLM"),
    ("later episodes", "VLSE"),
];
const SCOPES: [(&str, SearchFilter); 2] = [
    ("search library", SearchFilter::Library),
    ("search uploads", SearchFilter::Uploads),
];
const SEARCHED: &str = "a";

pub async fn ask(tube: &Tube, save: Option<&Path>) -> Result<(), Failure> {
    let mut failed = 0;
    for (name, id) in PAGES {
        let outcome = open(tube, name, &Question::page(id), save).await;
        failed += usize::from(!report(name, outcome));
    }
    for (name, filter) in SCOPES {
        let outcome = search(tube, name, filter, save).await;
        failed += usize::from(!report(name, outcome));
    }
    failed += check_whole_lists(tube).await?;
    verdict(failed)
}

async fn check_whole_lists(tube: &Tube) -> Result<usize, Failure> {
    let own = tube.answer(&Question::page(OWN_PLAYLISTS)).await?;
    let own = parse::page(&own, None)?;
    let items = own.shelves.iter().flat_map(|shelf| &shelf.items);
    let lists = items.filter_map(|item| match item {
        Item::Collection(about) if about.kind == CollectionKind::Playlist => Some(&about.link),
        _ => None,
    });
    let mut failed = 0;
    for (number, link) in lists.enumerate() {
        let outcome = browse::whole_list(tube, link.id.as_str()).await;
        failed += usize::from(!report(&format!("whole list {number}"), outcome));
    }
    Ok(failed)
}

async fn open(
    tube: &Tube,
    name: &str,
    question: &Question,
    save: Option<&Path>,
) -> Result<String, Failure> {
    let started = Instant::now();
    let answer = tube.answer(question).await?;
    let took = started.elapsed().as_millis();
    keep(save, name, &answer)?;
    let page = parse::page(&answer, None)?;
    let more = match browse::next_of(&page) {
        Some(next) => {
            let answer = tube.answer(&Question::MoreOfPage(next)).await?;
            keep(save, &format!("{name} more"), &answer)?;
            browse::count(&parse::page(&answer, None)?.shelves)
        }
        None => 0,
    };
    Ok(format!("{took:>4} ms  {}, {more} more", describe(&page)))
}

pub fn songs(page: &Page) -> Vec<&Song> {
    let items = page.shelves.iter().flat_map(|shelf| &shelf.items);
    items
        .filter_map(|item| match item {
            Item::Song(song) => Some(song),
            _ => None,
        })
        .collect()
}

fn describe(page: &Page) -> String {
    let songs = songs(page);
    let marked = |has: fn(&Marks) -> bool| songs.iter().filter(|song| has(&song.marks)).count();
    let unknown = match page.skipped.as_slice() {
        [] => String::new(),
        names => format!("  unknown: {}", names.join(", ")),
    };
    format!(
        "{} shelves, {} items, {} songs (opinion {}, library {}, entry {}, history {}){unknown}",
        page.shelves.len(),
        browse::count(&page.shelves),
        songs.len(),
        marked(|marks| marks.opinion.is_some()),
        marked(|marks| marks.library.is_some()),
        marked(|marks| marks.playlist_entry.is_some()),
        marked(|marks| marks.history_entry.is_some()),
    )
}

async fn search(
    tube: &Tube,
    name: &str,
    filter: SearchFilter,
    save: Option<&Path>,
) -> Result<String, Failure> {
    let question = Question::Search {
        text: SEARCHED.to_owned(),
        filter: Some(filter),
    };
    let answer = tube.answer(&question).await?;
    keep(save, name, &answer)?;
    let found = parse::search(&answer)?;
    Ok(format!("{} results", browse::count(&found.shelves)))
}

fn keep(folder: Option<&Path>, name: &str, answer: &Value) -> Result<(), Failure> {
    let Some(folder) = folder else {
        return Ok(());
    };
    fs::create_dir_all(folder)?;
    let file = folder.join(format!("{}.json", name.replace(' ', "-")));
    Ok(fs::write(file, serde_json::to_vec(answer)?)?)
}
