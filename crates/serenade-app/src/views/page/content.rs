use std::collections::HashSet;

use serenade_core::{
    VideoId,
    catalogue::{
        Category, CollectionKind, Continuation, Found, Header, Item, Page, Shelf, Song, SongKind,
    },
    settings::ListKind,
};
use serenade_innertube::request::catalogue::SearchFilter;

use super::plan::card_columns;
use crate::{router::Route, texts};

const VIDEOS_BELOW_A_SEARCH: usize = 5;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub header: Option<Header>,
    pub chips: Vec<Category>,
    pub countries: Vec<String>,
    pub corrected: Option<String>,
    pub sections: Vec<Section>,
    pub next: Option<Continuation>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub title: Option<String>,
    pub is_best: bool,
    pub more: Option<Route>,
    pub items: Vec<Item>,
    pub next: Option<Continuation>,
    pub layout: Layout,
    pub sorted: Option<Sorted>,
    pub can_retry: bool,
    pub is_unfolded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    Best,
    Strip { is_wide: bool },
    Cards { is_wide: bool },
    Picks,
    Rows,
    Tiles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Column {
    Title,
    Artist,
    Album,
    Plays,
    Length,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sort {
    pub by: Column,
    pub is_descending: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Sorted {
    pub sort: Sort,
    order: Vec<usize>,
}

pub fn list_kind(route: &Route) -> Option<ListKind> {
    let link = match route {
        Route::Charts => return Some(ListKind::Charts),
        Route::Search { .. } => return Some(ListKind::Search),
        Route::Library(_) => return Some(ListKind::Library),
        Route::Liked | Route::SavedFromYouTube => return Some(ListKind::Playlist),
        Route::Downloads => return Some(ListKind::Downloads),
        Route::Page(link) => link,
        _ => return None,
    };
    let id = link.id.as_str();
    let kinds = [
        ("MPREb_", ListKind::Album),
        ("VL", ListKind::Playlist),
        ("MPSP", ListKind::Podcast),
        ("UC", ListKind::Artist),
        ("MPLA", ListKind::Artist),
    ];
    let known = kinds.into_iter().find(|(start, _)| id.starts_with(start));
    known.map(|(_, kind)| kind)
}

impl Content {
    pub fn from_page(page: Page, kind: Option<ListKind>) -> Self {
        let is_only = page.shelves.len() == 1 && page.next.is_none();
        let shelves = page
            .shelves
            .into_iter()
            .filter(|shelf| !shelf.items.is_empty());
        Self {
            header: page.header,
            chips: page.chips,
            countries: page.countries,
            corrected: None,
            sections: shelves
                .map(|shelf| Section::new(shelf, kind, is_only))
                .collect(),
            next: page.next,
        }
    }

    pub fn from_found(found: Found) -> Self {
        let best = found.best.map(|item| Section {
            is_best: true,
            layout: Layout::Best,
            ..Section::untitled(vec![item])
        });
        let is_only = found.shelves.len() == 1 && best.is_none();
        let shelves = found
            .shelves
            .into_iter()
            .filter(|shelf| !shelf.items.is_empty());
        let kind = Some(ListKind::Search);
        Self {
            corrected: found.corrected,
            sections: best
                .into_iter()
                .chain(shelves.map(|shelf| Section::new(shelf, kind, is_only)))
                .collect(),
            next: found.next,
            ..Self::default()
        }
    }

    pub fn add(&mut self, more: Self) {
        let from_youtube = self.take_from_youtube();
        self.sections.extend(more.sections);
        self.sections.extend(from_youtube);
        self.next = more.next;
    }

    pub fn end_with_youtube(&mut self, text: &str, videos: Vec<Item>) {
        self.take_from_youtube();
        let known: HashSet<_> = self.sections.iter().flat_map(Section::song_ids).collect();
        let is_new = |item: &Item| song_id(item).is_some_and(|id| !known.contains(id));
        let videos = videos.into_iter().filter(is_new);
        let videos: Vec<_> = videos.take(VIDEOS_BELOW_A_SEARCH).collect();
        if videos.is_empty() {
            return;
        }
        self.sections.push(Section {
            title: Some(texts::more_from_youtube().to_string()),
            more: Some(Route::Search {
                text: text.to_owned(),
                filter: Some(SearchFilter::YouTube),
            }),
            ..Section::untitled(videos)
        });
    }

    fn take_from_youtube(&mut self) -> Option<Section> {
        self.sections.pop_if(|last| last.leads_to_youtube())
    }

    pub fn is_empty(&self) -> bool {
        let has_cover = |header: &Header| header.cover.is_some();
        self.sections.is_empty() && !self.header.as_ref().is_some_and(has_cover)
    }
}

impl Section {
    fn new(shelf: Shelf, kind: Option<ListKind>, is_only: bool) -> Self {
        let layout = layout_of(&shelf.items, kind, is_only);
        Self {
            title: shelf.title,
            more: shelf.more.map(Route::from),
            next: shelf.next,
            layout,
            ..Self::untitled(shelf.items)
        }
    }

    pub fn untitled(items: Vec<Item>) -> Self {
        Self {
            title: None,
            is_best: false,
            more: None,
            items,
            next: None,
            layout: Layout::Rows,
            sorted: None,
            can_retry: false,
            is_unfolded: false,
        }
    }

    /// Whether these items fill more than one line and no page of their own shows them all.
    pub fn can_unfold(&self, width: f32) -> bool {
        match self.layout {
            Layout::Strip { is_wide } => {
                self.more.is_none() && self.items.len() > card_columns(width, is_wide)
            }
            _ => false,
        }
    }

    pub fn unfold(&mut self, is_unfolded: bool) {
        self.layout = match self.layout {
            Layout::Strip { is_wide } if is_unfolded => Layout::Cards { is_wide },
            Layout::Cards { is_wide } if !is_unfolded => Layout::Strip { is_wide },
            other => other,
        };
        self.is_unfolded = is_unfolded;
    }

    fn leads_to_youtube(&self) -> bool {
        matches!(
            self.more,
            Some(Route::Search {
                filter: Some(SearchFilter::YouTube),
                ..
            })
        )
    }

    fn song_ids(&self) -> impl Iterator<Item = &VideoId> {
        self.items.iter().filter_map(song_id)
    }

    /// Search results come in pages that repeat some of the earlier ones.
    pub fn add_new(&mut self, items: Vec<Item>) {
        let known: HashSet<_> = self.song_ids().cloned().collect();
        let is_new = |item: &Item| song_id(item).is_none_or(|id| !known.contains(id));
        self.items.extend(items.into_iter().filter(is_new));
    }

    pub fn item(&self, place: usize) -> Option<&Item> {
        let index = match &self.sorted {
            Some(sorted) => *sorted.order.get(place)?,
            None => place,
        };
        self.items.get(index)
    }

    pub fn remove(&mut self, place: usize) -> Option<Item> {
        let index = match &self.sorted {
            Some(sorted) => *sorted.order.get(place)?,
            None => place,
        };
        if index >= self.items.len() {
            return None;
        }
        let item = self.items.remove(index);
        self.sort(self.sorted.as_ref().map(|sorted| sorted.sort));
        Some(item)
    }

    pub fn songs(&self) -> impl Iterator<Item = (usize, &Song)> {
        (0..self.items.len()).filter_map(|place| match self.item(place)? {
            Item::Song(song) => Some((place, song)),
            _ => None,
        })
    }

    pub fn has(&self, column: Column) -> bool {
        self.songs().any(|(_, song)| match column {
            Column::Title => true,
            Column::Artist => !song.artists.is_empty(),
            Column::Album => song.album.is_some(),
            Column::Plays => song.note.is_some(),
            Column::Length => song.duration.is_some(),
        })
    }

    pub fn sort(&mut self, sort: Option<Sort>) {
        self.sorted = sort.map(|sort| {
            let mut order: Vec<_> = (0..self.items.len()).collect();
            order.sort_by_cached_key(|index| Key::of(&self.items[*index], sort));
            Sorted { sort, order }
        });
    }
}

impl Sort {
    pub fn after_click(now: Option<Self>, by: Column) -> Option<Self> {
        let starts_descending = by == Column::Plays;
        match now {
            Some(now) if now.by == by && now.is_descending == starts_descending => Some(Self {
                by,
                is_descending: !starts_descending,
            }),
            Some(now) if now.by == by => None,
            _ => Some(Self {
                by,
                is_descending: starts_descending,
            }),
        }
    }
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Text(String),
    TextFromEnd(std::cmp::Reverse<String>),
    Number(i128),
    Unknown,
}

impl Key {
    fn of(item: &Item, sort: Sort) -> Self {
        let Item::Song(song) = item else {
            return Self::Unknown;
        };
        let text = match sort.by {
            Column::Title => Some(song.title.clone()),
            Column::Artist => song.artists.first().map(|artist| artist.name.clone()),
            Column::Album => song.album.as_ref().map(|album| album.name.clone()),
            Column::Plays | Column::Length => None,
        };
        let number = match sort.by {
            Column::Length => song.duration.map(|length| length.as_millis() as i128),
            Column::Plays => song.note.as_deref().and_then(count_in).map(i128::from),
            Column::Title | Column::Artist | Column::Album => None,
        };
        match (text.map(|text| text.to_lowercase()), number) {
            (Some(text), _) if sort.is_descending => Self::TextFromEnd(std::cmp::Reverse(text)),
            (Some(text), _) => Self::Text(text),
            (None, Some(number)) if sort.is_descending => Self::Number(-number),
            (None, Some(number)) => Self::Number(number),
            (None, None) => Self::Unknown,
        }
    }
}

fn count_in(note: &str) -> Option<u64> {
    let first = note.split_whitespace().next()?.replace(',', "");
    let (digits, factor) = match first.chars().last()? {
        'K' => (&first[..first.len() - 1], 1e3),
        'M' => (&first[..first.len() - 1], 1e6),
        'B' => (&first[..first.len() - 1], 1e9),
        _ => (first.as_str(), 1.0),
    };
    let number: f64 = digits.parse().ok()?;
    (number >= 0.0).then_some((number * factor).round() as u64)
}

fn layout_of(items: &[Item], kind: Option<ListKind>, is_only: bool) -> Layout {
    let songs = items.iter().filter(|item| matches!(item, Item::Song(_)));
    let song_count = songs.count();
    let has_only_videos = items.iter().all(|item| match item {
        Item::Song(song) => song.kind == SongKind::Video,
        _ => false,
    });
    if items.iter().all(|item| matches!(item, Item::Category(_))) {
        return Layout::Tiles;
    }
    let is_mixed = song_count < items.len();
    if song_count == 0 || (is_mixed && kind.is_none()) {
        return if is_only {
            Layout::Cards { is_wide: false }
        } else {
            Layout::Strip { is_wide: false }
        };
    }
    if is_mixed {
        return Layout::Rows;
    }
    match kind {
        None | Some(ListKind::Artist) if has_only_videos && is_only => {
            Layout::Cards { is_wide: true }
        }
        None | Some(ListKind::Artist) if has_only_videos => Layout::Strip { is_wide: true },
        None if !is_only => Layout::Picks,
        _ => Layout::Rows,
    }
}

fn song_id(item: &Item) -> Option<&VideoId> {
    match item {
        Item::Song(song) => Some(&song.id),
        _ => None,
    }
}

pub fn is_round(item: &Item) -> bool {
    matches!(item, Item::Collection(collection) if collection.kind == CollectionKind::Artist)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serenade_core::{
        PageId,
        catalogue::{Named, PageLink},
    };
    use serenade_innertube::parse;
    use serenade_testkit::{fixture, song};

    use super::*;

    fn page(name: &str, id: &str) -> Content {
        let route = Route::from(PageLink {
            id: PageId::parse(id).unwrap(),
            params: None,
        });
        let link = route.link().map(|link| link.id);
        let page = parse::page(&fixture(name), link.as_ref()).unwrap();
        Content::from_page(page, list_kind(&route))
    }

    fn layouts(content: &Content) -> Vec<Layout> {
        content
            .sections
            .iter()
            .map(|section| section.layout)
            .collect()
    }

    #[test]
    fn every_recorded_page_gets_a_fitting_layout() {
        let strip = Layout::Strip { is_wide: false };
        let videos = Layout::Strip { is_wide: true };
        let home = page("home", "FEmusic_home");
        assert!(layouts(&home).iter().all(|layout| *layout == strip));
        let album = page("album", "MPREb_7ltM34kr0mH");
        assert_eq!(layouts(&album), [Layout::Rows, strip]);
        let artist = page("artist", "UCRr1xG_2WIDs18a6cIiCxeA");
        assert_eq!(
            layouts(&artist)[..5],
            [Layout::Rows, strip, strip, videos, videos]
        );
        let explore = page("explore", "FEmusic_explore");
        assert_eq!(
            layouts(&explore),
            [Layout::Tiles, strip, Layout::Tiles, videos]
        );
        let playlist = page("playlist", "VLRDCLAK5uy");
        assert_eq!(layouts(&playlist), [Layout::Rows]);
    }

    #[test]
    fn a_search_starts_with_the_best_match() {
        let found = parse::search(&fixture("search")).unwrap();
        let content = Content::from_found(found);
        assert_eq!(layouts(&content), [Layout::Best, Layout::Rows]);
        let albums = parse::search(&fixture("search_albums")).unwrap();
        let cards = Layout::Cards { is_wide: false };
        assert_eq!(layouts(&Content::from_found(albums)), [cards]);
        let nothing = parse::search(&fixture("search_nothing")).unwrap();
        assert!(Content::from_found(nothing).is_empty());
    }

    #[test]
    fn a_search_ends_with_new_videos_of_youtube() {
        let ids = |content: &Content| -> Vec<String> {
            let last = content.sections.last().unwrap();
            last.song_ids().map(|id| id.as_str().to_owned()).collect()
        };
        let video = |id: &str| Item::Song(song(id));
        let new: Vec<_> = (0..9).map(|number| format!("{number:011}")).collect();
        let mut content = Content::from_found(parse::search(&fixture("search")).unwrap());
        let above = content.sections.len();
        let known = content.sections[1].song_ids().next().unwrap().to_string();
        let videos = || {
            let new = new.iter().map(|id| video(id));
            [video(&known)].into_iter().chain(new).collect()
        };
        content.end_with_youtube("queen", videos());
        assert_eq!(ids(&content), new[..5]);
        content.end_with_youtube("queen", videos());
        assert_eq!(content.sections.len(), above + 1);
        content.add(Content {
            sections: vec![Section::untitled(vec![video("aaaaaaaaaaa")])],
            ..Content::default()
        });
        assert_eq!(content.sections.len(), above + 2);
        assert_eq!(ids(&content), new[..5]);
        content.end_with_youtube("queen", vec![video(&known)]);
        assert_eq!(content.sections.len(), above + 1);
    }

    #[test]
    fn repeated_results_are_shown_once() {
        let video = |id: &str| Item::Song(song(id));
        let mut section = Section::untitled(vec![video("aaaaaaaaaaa")]);
        section.add_new(vec![video("aaaaaaaaaaa"), video("bbbbbbbbbbb")]);
        assert_eq!(section.items.len(), 2);
    }

    #[test]
    fn counts_in_notes_become_numbers() {
        assert_eq!(count_in("869M plays"), Some(869_000_000));
        assert_eq!(count_in("7.8M views"), Some(7_800_000));
        assert_eq!(count_in("11K views • 2h ago"), Some(11_000));
        assert_eq!(count_in("1,204 views"), Some(1_204));
        for text in ["", "Dec 3", "K", "ünï plays", "-4 plays"] {
            assert_eq!(count_in(text), None, "{text}");
        }
    }

    #[test]
    fn unknown_values_stay_last_in_both_directions() {
        let with = |id, title: &str, seconds: Option<u64>| {
            let mut song = song(id);
            song.title = title.to_owned();
            song.duration = seconds.map(Duration::from_secs);
            song.artists = vec![Named {
                name: title.to_owned(),
                page: None,
            }];
            Item::Song(song)
        };
        let mut section = Section::untitled(vec![
            with("aaaaaaaaaaa", "b", Some(20)),
            with("bbbbbbbbbbb", "C", None),
            with("ccccccccccc", "a", Some(10)),
        ]);
        let mut titles = |sort| {
            section.sort(sort);
            let titles = section.songs().map(|(_, song)| song.title.clone());
            titles.collect::<String>()
        };
        let up = Sort::after_click(None, Column::Length);
        assert_eq!(titles(up), "abC");
        let down = Sort::after_click(up, Column::Length);
        assert_eq!(titles(down), "baC");
        assert_eq!(titles(Sort::after_click(down, Column::Length)), "bCa");
        let by_name = Sort::after_click(down, Column::Title);
        assert_eq!(titles(by_name), "abC");
        assert_eq!(titles(Sort::after_click(by_name, Column::Title)), "Cba");
    }
}
