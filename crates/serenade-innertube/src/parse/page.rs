use serde_json::Value;
use serenade_core::{
    PageId, PlaylistId, VideoId,
    catalogue::{
        Category, CollectionKind, Continuation, Found, Header, Item, Named, Page, PageLink, Shelf,
        Song, SongKind, Suggestions,
    },
};

use super::{
    find_all,
    item::{FirstNote, Look, best_result, item, playlist, podcast_playlist, song},
    text::{Details, browse, cover, is_explicit, named, plain},
    ties,
};
use crate::TubeError;

pub fn page(answer: &Value, link: Option<&PageId>) -> Result<Page, TubeError> {
    let mut reader = Reader::read(answer, FirstNote::IsContent)?;
    if let Some(block) = answer.get("header") {
        reader.header(block);
    }
    let mut page = Page {
        chips: chips(answer),
        countries: countries(answer),
        next: reader.next,
        skipped: reader.skipped,
        shelves: reader.shelves,
        header: reader.header,
    };
    if let Some(header) = &mut page.header {
        header.description = header.description.take().or(reader.about);
    }
    if let Some(link) = link {
        complete(&mut page, link);
    }
    Ok(page)
}

pub fn search(answer: &Value) -> Result<Found, TubeError> {
    let reader = Reader::read(answer, first_note_of_results(answer))?;
    Ok(Found {
        corrected: reader.corrected,
        best: reader.best,
        shelves: reader.shelves,
        next: reader.next,
        skipped: reader.skipped,
    })
}

pub fn suggestions(answer: &Value) -> Result<Suggestions, TubeError> {
    if answer.get("contents").is_none() && answer.get("responseContext").is_none() {
        return Err(TubeError::Changed("the suggestions are missing"));
    }
    let blocks = || {
        find_all(answer, "searchSuggestionsSectionRenderer")
            .into_iter()
            .flat_map(|section| list(&section["contents"]))
    };
    let text = |block: &Value| {
        ["searchSuggestionRenderer", "historySuggestionRenderer"]
            .into_iter()
            .find_map(|name| plain(&block.get(name)?["suggestion"]))
    };
    Ok(Suggestions {
        texts: blocks().filter_map(text).collect(),
        items: blocks()
            .filter_map(|block| item(block, FirstNote::NamesTheKind))
            .collect(),
    })
}

pub fn resolved_page(answer: &Value) -> Result<PageLink, TubeError> {
    browse(&answer["endpoint"]).ok_or(TubeError::NotFound)
}

pub(super) fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

pub(super) fn block_name(block: &Value) -> String {
    let name = block.as_object().and_then(|fields| fields.keys().next());
    name.map_or("no block", String::as_str).to_owned()
}

pub(super) fn continuation(holder: &Value) -> Option<Continuation> {
    list(&holder["continuations"])
        .find_map(|next| {
            ["nextContinuationData", "nextRadioContinuationData"]
                .into_iter()
                .find_map(|name| next[name]["continuation"].as_str())
        })
        .map(|token| Continuation(token.to_owned()))
}

fn is_missing(answer: &Value) -> bool {
    answer.get("contents").is_none()
        && answer["microformat"]["microformatDataRenderer"]["noindex"] == true
}

fn item_continuation(block: &Value) -> Option<Continuation> {
    let endpoint = &block.get("continuationItemRenderer")?["continuationEndpoint"];
    let token = find_all(endpoint, "token").into_iter().next()?.as_str()?;
    Some(Continuation(token.to_owned()))
}

fn first_note_of_results(answer: &Value) -> FirstNote {
    let is_filtered = find_all(answer, "chipCloudChipRenderer")
        .into_iter()
        .any(|chip| chip["isSelected"] == true);
    if is_filtered {
        FirstNote::IsContent
    } else {
        FirstNote::NamesTheKind
    }
}

#[derive(Default)]
struct Reader {
    first_note: FirstNote,
    header: Option<Header>,
    about: Option<String>,
    corrected: Option<String>,
    best: Option<Item>,
    shelves: Vec<Shelf>,
    last_is_loose: bool,
    next: Option<Continuation>,
    skipped: Vec<String>,
}

impl Reader {
    fn read(answer: &Value, first_note: FirstNote) -> Result<Self, TubeError> {
        let mut reader = Self {
            first_note,
            ..Self::default()
        };
        let known = reader.continued(answer) || reader.contents(&answer["contents"]);
        if !known && is_missing(answer) {
            return Err(TubeError::NotFound);
        }
        if !known {
            return Err(TubeError::Changed("the page has no known content"));
        }
        Ok(reader)
    }

    fn continued(&mut self, answer: &Value) -> bool {
        let appended = list(&answer["onResponseReceivedActions"])
            .filter_map(|action| action.get("appendContinuationItemsAction"))
            .map(|action| &action["continuationItems"])
            .next();
        if let Some(items) = appended {
            self.shelf(None, None, items, None);
            return true;
        }
        let more = &answer["continuationContents"];
        if let Some(sections) = more.get("sectionListContinuation") {
            self.sections(sections);
            return true;
        }
        let shelf = [
            "musicPlaylistShelfContinuation",
            "musicShelfContinuation",
            "gridContinuation",
        ]
        .into_iter()
        .find_map(|name| more.get(name));
        if let Some(shelf) = shelf {
            let items = shelf.get("contents").unwrap_or(&shelf["items"]);
            self.shelf(None, None, items, continuation(shelf));
        }
        shelf.is_some()
    }

    fn contents(&mut self, contents: &Value) -> bool {
        let columns = [
            "singleColumnBrowseResultsRenderer",
            "twoColumnBrowseResultsRenderer",
            "tabbedSearchResultsRenderer",
        ]
        .into_iter()
        .find_map(|name| contents.get(name))
        .unwrap_or(&Value::Null);
        let tabs = || list(&columns["tabs"]).map(|tab| &tab["tabRenderer"]);
        let is_filled = |tab: &&Value| tab["content"].get("sectionListRenderer").is_some();
        let tab = tabs()
            .filter(is_filled)
            .find(|tab| tab["selected"] == true)
            .or_else(|| tabs().find(is_filled))
            .unwrap_or(&Value::Null);
        let lists = [
            contents.get("sectionListRenderer"),
            tab["content"].get("sectionListRenderer"),
            columns["secondaryContents"].get("sectionListRenderer"),
        ];
        for sections in lists.into_iter().flatten() {
            self.sections(sections);
        }
        lists.iter().any(Option::is_some)
    }

    fn sections(&mut self, holder: &Value) {
        for block in list(&holder["contents"]) {
            self.section(block);
        }
        self.next = continuation(holder).or(self.next.take());
    }

    fn section(&mut self, block: &Value) {
        if let Some(next) = item_continuation(block) {
            self.next = Some(next);
            return;
        }
        let Some((name, inner)) = block.as_object().and_then(|fields| fields.iter().next()) else {
            self.skipped.push(block_name(block));
            return;
        };
        match name.as_str() {
            "musicCarouselShelfRenderer" | "musicImmersiveCarouselShelfRenderer" => {
                let header = &inner["header"]["musicCarouselShelfBasicHeaderRenderer"];
                let more = &header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"];
                let title = plain(&header["title"]);
                self.shelf(title, browse(more), &inner["contents"], None);
            }
            "gridRenderer" => {
                let title = plain(&inner["header"]["gridHeaderRenderer"]["title"]);
                self.shelf(title, None, &inner["items"], continuation(inner));
            }
            "musicShelfRenderer" | "musicPlaylistShelfRenderer" => {
                if inner.get("contents").is_some() {
                    let title = plain(&inner["title"]);
                    let more = browse(&inner["bottomEndpoint"]);
                    self.shelf(title, more, &inner["contents"], continuation(inner));
                }
            }
            "musicDescriptionShelfRenderer" => {
                self.about = self.about.take().or(plain(&inner["description"]));
            }
            "musicCardShelfRenderer" => {
                self.best = best_result(inner);
                if self.best.is_none() {
                    self.skipped.push(block_name(block));
                }
                for row in list(&inner["contents"]) {
                    self.loose(row);
                }
                self.credit_best_artist();
            }
            "itemSectionRenderer" => {
                for row in list(&inner["contents"]) {
                    self.section(row);
                }
            }
            "showingResultsForRenderer" | "didYouMeanRenderer" => {
                self.corrected = plain(&inner["correctedQuery"]);
            }
            "messageRenderer" | "musicNotifierShelfRenderer" => {}
            "musicResponsiveHeaderRenderer" | "musicEditablePlaylistDetailHeaderRenderer" => {
                self.header(block);
            }
            _ => self.loose(block),
        }
    }

    fn credit_best_artist(&mut self) {
        let Some(Item::Collection(best)) = &self.best else {
            return;
        };
        if best.kind != CollectionKind::Artist {
            return;
        }
        let artist = Named {
            name: best.title.clone(),
            page: Some(best.link.id.clone()),
        };
        let shown_with_the_artist = self.shelves.iter_mut().flat_map(|shelf| &mut shelf.items);
        for item in shown_with_the_artist {
            if let Item::Song(song) = item
                && song.artists.is_empty()
            {
                song.artists.push(artist.clone());
            }
        }
    }

    fn loose(&mut self, row: &Value) {
        if row.get("messageRenderer").is_some() {
            return;
        }
        let Some(item) = item(row, self.first_note) else {
            self.skipped.push(block_name(row));
            return;
        };
        match self.shelves.last_mut() {
            Some(shelf) if self.last_is_loose => shelf.items.push(item),
            _ => self.shelves.push(Shelf {
                title: None,
                more: None,
                items: vec![item],
                next: None,
            }),
        }
        self.last_is_loose = true;
    }

    fn shelf(
        &mut self,
        title: Option<String>,
        more: Option<PageLink>,
        rows: &Value,
        next: Option<Continuation>,
    ) {
        let mut shelf = Shelf {
            title,
            more,
            items: Vec::new(),
            next,
        };
        for row in list(rows) {
            if let Some(next) = item_continuation(row) {
                shelf.next = Some(next);
            } else if let Some(item) = item(row, self.first_note) {
                shelf.items.push(item);
            } else {
                self.skipped.push(block_name(row));
            }
        }
        if !shelf.items.is_empty() || shelf.next.is_some() {
            self.shelves.push(shelf);
            self.last_is_loose = false;
        }
    }

    fn header(&mut self, block: &Value) {
        let Some((name, inner)) = block.as_object().and_then(|fields| fields.iter().next()) else {
            return;
        };
        if let Some(nested) = inner.get("header").filter(|_| name.contains("Editable")) {
            self.header(nested);
            if let Some(header) = &mut self.header {
                header.tie = ties::owning(inner);
                header.description = header.description.take().or(ties::description(inner));
            }
            return;
        }
        if let Some(header) = header(inner) {
            self.header = Some(header);
        }
    }
}

fn header(inner: &Value) -> Option<Header> {
    let title = plain(&inner["title"])?;
    let mut by: Vec<Named> = Details::read([&inner["straplineTextOne"]]).artists;
    if by.is_empty() {
        by.extend(unlinked_strapline(inner).or_else(|| owner(inner)));
    }
    let progress = &inner["progress"]["musicPlaybackProgressRenderer"]["durationText"];
    let texts = [
        &inner["subtitle"],
        &inner["secondSubtitle"],
        &inner["monthlyListenerCount"],
        progress,
    ];
    let description = [
        &inner["description"]["musicDescriptionShelfRenderer"]["description"],
        &inner["description"],
    ];
    let picture = ["foregroundThumbnail", "thumbnail"]
        .into_iter()
        .find_map(|name| inner.get(name));
    Some(Header {
        title,
        by,
        notes: Details::read(texts).notes,
        description: description.into_iter().find_map(plain),
        cover: picture.and_then(cover),
        explicit: is_explicit(&inner["subtitleBadge"]) || is_explicit(&inner["subtitleBadges"]),
        plays: header_plays(inner),
        radio: button_list(&inner["startRadioButton"]),
        tie: ties::tie(inner),
    })
}

fn unlinked_strapline(inner: &Value) -> Option<Named> {
    let run = inner["straplineTextOne"]["runs"].get(0)?;
    named(run)
}

fn owner(inner: &Value) -> Option<Named> {
    let stack = &inner["facepile"]["avatarStackViewModel"];
    let tap = &stack["rendererContext"]["commandContext"]["onTap"]["innertubeCommand"];
    Some(Named {
        name: stack["text"]["content"].as_str()?.to_owned(),
        page: browse(tap).map(|link| link.id),
    })
}

fn header_plays(inner: &Value) -> Option<PlaylistId> {
    list(&inner["buttons"])
        .filter_map(|button| button.get("musicPlayButtonRenderer"))
        .find_map(|button| playlist(&button["playNavigationEndpoint"]))
        .or_else(|| button_list(&inner["playButton"]))
}

fn button_list(button: &Value) -> Option<PlaylistId> {
    playlist(&button["buttonRenderer"]["navigationEndpoint"])
}

fn chips(answer: &Value) -> Vec<Category> {
    find_all(&answer["contents"], "chipCloudChipRenderer")
        .into_iter()
        .filter_map(|chip| {
            Some(Category {
                title: plain(&chip["text"])?,
                link: browse(&chip["navigationEndpoint"])?,
            })
        })
        .collect()
}

fn countries(answer: &Value) -> Vec<String> {
    find_all(&answer["frameworkUpdates"], "musicFormBooleanChoice")
        .into_iter()
        .filter_map(|choice| choice["opaqueToken"].as_str())
        .filter(|code| code.len() == 2)
        .map(str::to_owned)
        .collect()
}

fn complete(page: &mut Page, link: &PageId) {
    let Some(header) = &mut page.header else {
        return;
    };
    if header.plays.is_none() {
        header.plays = podcast_playlist(link);
    }
    let is_album = link.is_album();
    let is_podcast = link.as_str().starts_with("MPSP");
    if is_album || is_podcast {
        let here = Named {
            name: header.title.clone(),
            page: Some(link.clone()),
        };
        let shelf = page.shelves.first_mut();
        for item in shelf.into_iter().flat_map(|shelf| &mut shelf.items) {
            let Item::Song(song) = item else { continue };
            song.album.get_or_insert_with(|| here.clone());
            song.cover = song.cover.take().or_else(|| header.cover.clone());
            if is_album && song.artists.is_empty() {
                song.artists.clone_from(&header.by);
            }
        }
    }
    if let Some(id) = link.episode() {
        let episode = episode_of(header, id);
        page.shelves.insert(
            0,
            Shelf {
                title: None,
                more: None,
                items: vec![Item::Song(episode)],
                next: None,
            },
        );
    }
}

pub fn prefer_songs(album: &mut Page, playlist: &Page) {
    let audio: Vec<&Song> = songs(&playlist.shelves).collect();
    let tracks = album.shelves.first_mut().into_iter();
    let tracks = tracks.flat_map(|shelf| &mut shelf.items).enumerate();
    for (at, item) in tracks {
        let Item::Song(track) = item else { continue };
        if track.kind != SongKind::Video {
            continue;
        }
        let same = |song: &&&Song| song.kind == SongKind::Song && song.title == track.title;
        let at_same_place = audio.get(at).filter(same);
        if let Some(song) = at_same_place.or_else(|| audio.iter().find(same)) {
            track.counterpart = Some(std::mem::replace(&mut track.id, song.id.clone()));
            track.kind = SongKind::Song;
        }
    }
}

pub fn has_videos(album: &Page) -> bool {
    let shelf = album.shelves.first().map(std::slice::from_ref);
    songs(shelf.unwrap_or_default()).any(|song| song.kind == SongKind::Video)
}

fn songs(shelves: &[Shelf]) -> impl Iterator<Item = &Song> {
    shelves
        .iter()
        .flat_map(|shelf| &shelf.items)
        .filter_map(|item| match item {
            Item::Song(song) => Some(song),
            _ => None,
        })
}

fn episode_of(header: &Header, id: VideoId) -> Song {
    let look = Look {
        title: Some(header.title.clone()),
        details: Details {
            album: header.by.first().cloned(),
            notes: header.notes.clone(),
            ..Details::default()
        },
        cover: &Value::Null,
        badges: &Value::Null,
        first_note: FirstNote::IsContent,
    };
    Song {
        cover: header.cover.clone(),
        explicit: header.explicit,
        ..song(id, SongKind::Episode, look)
    }
}
