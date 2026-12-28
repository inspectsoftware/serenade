use std::time::Duration;

use url::Url;

use crate::{PageId, PlaylistId, VideoId, catalogue::PageLink};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pasted {
    Words,
    Song {
        song: VideoId,
        list: Option<PlaylistId>,
        start: Duration,
    },
    Page(PageLink),
    Channel(Url),
    Search(String),
    Broken(BrokenLink),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum BrokenLink {
    #[error("this link has no valid song in it")]
    Song,
    #[error("this link has no valid playlist in it")]
    Playlist,
    #[error("this link has no valid page in it")]
    Page,
    #[error("this kind of YouTube link cannot be opened here")]
    Unknown,
}

const MUSIC: &str = "https://music.youtube.com";

pub fn to_song(song: &VideoId) -> String {
    format!("{MUSIC}/watch?v={song}")
}

pub fn to_page(page: &PageId) -> String {
    let id = page.as_str();
    if let Some(list) = id.strip_prefix("VL") {
        format!("{MUSIC}/playlist?list={list}")
    } else if let Some(podcast) = id.strip_prefix("MPSP") {
        format!("{MUSIC}/podcast/{podcast}")
    } else {
        format!("{MUSIC}/browse/{id}")
    }
}

pub fn read(text: &str) -> Pasted {
    let Some(url) = youtube_url(text.trim()) else {
        return Pasted::Words;
    };
    let mut path = url.path_segments().into_iter().flatten();
    let first = path.next().unwrap_or_default();
    let second = path.next().unwrap_or_default();
    if url.host_str() == Some("youtu.be") {
        return song(&url, first);
    }
    let list = || query(&url, "list");
    match first {
        "watch" => match (query(&url, "v"), list()) {
            (None, Some(list)) => playlist(&list),
            (id, _) => song(&url, &id.unwrap_or_default()),
        },
        "shorts" | "live" | "embed" | "v" => song(&url, second),
        "playlist" => playlist(&list().unwrap_or_default()),
        "podcast" => page(&format!("MPSP{second}"), second),
        "channel" | "browse" => page(second, second),
        "search" | "results" => ["q", "search_query"]
            .into_iter()
            .find_map(|name| query(&url, name))
            .map_or(Pasted::Broken(BrokenLink::Unknown), Pasted::Search),
        "c" | "user" if !second.is_empty() => channel(&format!("/{first}/{second}")),
        handle if handle.len() > 1 && handle.starts_with('@') => channel(&format!("/{handle}")),
        _ => Pasted::Broken(BrokenLink::Unknown),
    }
}

fn youtube_url(text: &str) -> Option<Url> {
    if text.contains(char::is_whitespace) || !text.contains(['/', '.']) {
        return None;
    }
    let url = Url::parse(text)
        .ok()
        .filter(Url::has_host)
        .or_else(|| Url::parse(&format!("https://{text}")).ok())?;
    let host = url.host_str()?;
    let is_youtube = matches!(url.scheme(), "http" | "https")
        && (host == "youtu.be"
            || ["youtube.com", "youtube-nocookie.com"]
                .iter()
                .any(|site| is_site(host, site)));
    is_youtube.then_some(url)
}

fn is_site(host: &str, site: &str) -> bool {
    host.strip_suffix(site)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

fn query(url: &Url, wanted: &str) -> Option<String> {
    url.query_pairs()
        .find(|(name, value)| name == wanted && !value.is_empty())
        .map(|(_, value)| value.into_owned())
}

fn song(url: &Url, id: &str) -> Pasted {
    let Some(song) = VideoId::parse(id) else {
        return Pasted::Broken(BrokenLink::Song);
    };
    let start = ["t", "start"]
        .into_iter()
        .find_map(|name| query(url, name))
        .and_then(|text| moment(&text));
    Pasted::Song {
        song,
        list: query(url, "list").and_then(|list| PlaylistId::parse(&list)),
        start: start.unwrap_or_default(),
    }
}

fn playlist(id: &str) -> Pasted {
    match PlaylistId::parse(id) {
        Some(list) => open(list.page()),
        None => Pasted::Broken(BrokenLink::Playlist),
    }
}

fn page(id: &str, part_from_link: &str) -> Pasted {
    match PageId::parse(id) {
        Some(id) if !part_from_link.is_empty() => open(id),
        _ => Pasted::Broken(BrokenLink::Page),
    }
}

fn open(id: PageId) -> Pasted {
    Pasted::Page(PageLink { id, params: None })
}

fn channel(path: &str) -> Pasted {
    Url::parse(MUSIC)
        .and_then(|music| music.join(path))
        .map_or(Pasted::Broken(BrokenLink::Unknown), Pasted::Channel)
}

fn moment(text: &str) -> Option<Duration> {
    let mut seconds = 0u64;
    let mut rest = text;
    for (unit, length) in [('h', 3600), ('m', 60), ('s', 1)] {
        if let Some((number, after)) = rest.split_once(unit) {
            seconds = seconds.checked_add(number.parse::<u64>().ok()?.checked_mul(length)?)?;
            rest = after;
        }
    }
    if !rest.is_empty() {
        seconds = seconds.checked_add(rest.parse().ok()?)?;
    }
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copied_link_leads_back_to_the_same_page() {
        for id in [
            "VLPL4fGSI1p",
            "MPREb_7ltM34kr0mH",
            "MPSPPLOpQdHiqzlE0",
            "UCRr1xG_2WIDs18a6cIiCxeA",
        ] {
            let id = PageId::parse(id).unwrap();
            assert_eq!(read(&to_page(&id)), open(id));
        }
        let song = VideoId::parse("gAjR4_CbPpQ").unwrap();
        let copied = read(&to_song(&song));
        assert!(matches!(copied, Pasted::Song { song: again, .. } if again == song));
    }

    const SONG: &str = "gAjR4_CbPpQ";

    fn plays(text: &str) -> (String, Option<String>, u64) {
        match read(text) {
            Pasted::Song { song, list, start } => (
                song.to_string(),
                list.map(|list| list.to_string()),
                start.as_secs(),
            ),
            other => panic!("{text} became {other:?}"),
        }
    }

    fn opens(text: &str) -> String {
        match read(text) {
            Pasted::Page(link) => link.id.to_string(),
            other => panic!("{text} became {other:?}"),
        }
    }

    #[test]
    fn every_form_of_a_song_link_plays() {
        for (text, start) in [
            ("https://music.youtube.com/watch?v=gAjR4_CbPpQ", 0),
            (
                "https://www.youtube.com/watch?app=desktop&v=gAjR4_CbPpQ&t=1m5s",
                65,
            ),
            ("http://m.youtube.com/watch?v=gAjR4_CbPpQ&t=90", 90),
            ("youtu.be/gAjR4_CbPpQ?si=abc&t=1h2m3s", 3723),
            ("  https://youtube.com/shorts/gAjR4_CbPpQ  ", 0),
            ("https://www.youtube.com/live/gAjR4_CbPpQ?t=bad", 0),
            (
                "https://www.youtube-nocookie.com/embed/gAjR4_CbPpQ?start=7",
                7,
            ),
        ] {
            assert_eq!(plays(text), (SONG.to_owned(), None, start), "{text}");
        }
        let (_, list, _) =
            plays("https://music.youtube.com/watch?v=gAjR4_CbPpQ&list=RDAMVMgAjR4_CbPpQ");
        assert_eq!(list.as_deref(), Some("RDAMVMgAjR4_CbPpQ"));
    }

    #[test]
    fn pages_open() {
        for (text, page) in [
            (
                "https://music.youtube.com/playlist?list=PL4fGSI1p",
                "VLPL4fGSI1p",
            ),
            (
                "https://www.youtube.com/watch?list=PL4fGSI1p",
                "VLPL4fGSI1p",
            ),
            ("https://music.youtube.com/channel/UCRr1xG_2", "UCRr1xG_2"),
            ("https://music.youtube.com/browse/MPREb_7ltM", "MPREb_7ltM"),
            ("https://music.youtube.com/podcast/PLabc", "MPSPPLabc"),
        ] {
            assert_eq!(opens(text), page, "{text}");
        }
    }

    #[test]
    fn channel_names_are_looked_up_at_youtube_music() {
        for (text, address) in [
            (
                "https://www.youtube.com/@DaftPunk/videos",
                "https://music.youtube.com/@DaftPunk",
            ),
            (
                "youtube.com/c/DaftPunk",
                "https://music.youtube.com/c/DaftPunk",
            ),
        ] {
            assert_eq!(read(text), Pasted::Channel(address.parse().unwrap()));
        }
    }

    #[test]
    fn a_shared_search_searches_again() {
        for text in [
            "https://music.youtube.com/search?q=daft+punk",
            "https://www.youtube.com/results?search_query=daft%20punk",
        ] {
            assert_eq!(read(text), Pasted::Search("daft punk".to_owned()));
        }
    }

    #[test]
    fn broken_links_say_what_is_wrong() {
        for (text, problem) in [
            ("https://youtu.be/", BrokenLink::Song),
            (
                "https://www.youtube.com/watch?v=gAjR4_CbPp",
                BrokenLink::Song,
            ),
            ("https://www.youtube.com/watch", BrokenLink::Song),
            ("https://youtube.com/playlist?list=", BrokenLink::Playlist),
            (
                "https://youtube.com/playlist?list=PL/../x",
                BrokenLink::Playlist,
            ),
            ("https://music.youtube.com/channel/", BrokenLink::Page),
            ("https://music.youtube.com/podcast/", BrokenLink::Page),
            ("https://www.youtube.com/feed/trending", BrokenLink::Unknown),
            ("https://www.youtube.com/@", BrokenLink::Unknown),
            ("https://music.youtube.com/", BrokenLink::Unknown),
        ] {
            assert_eq!(read(text), Pasted::Broken(problem), "{text}");
        }
    }

    #[test]
    fn everything_else_is_searched_as_words() {
        for text in [
            "",
            "daft punk",
            "AC/DC",
            "R.E.M.",
            "gAjR4_CbPpQ",
            "https://open.spotify.com/track/1",
            "https://youtube.com.evil.example/watch?v=gAjR4_CbPpQ",
            "https://notyoutube.com/watch?v=gAjR4_CbPpQ",
            "listen to https://youtu.be/gAjR4_CbPpQ now",
            "file:///C:/youtube.com",
            "https://",
            "🎵/🎵",
        ] {
            assert_eq!(read(text), Pasted::Words, "{text}");
        }
    }
}
