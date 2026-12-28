use std::time::Duration;

use serde_json::Value;
use serenade_core::{
    PageId,
    catalogue::{Cover, Named, PageLink},
};
use url::Url;

const SEPARATOR: &str = "•";

pub(super) fn runs(text: &Value) -> impl Iterator<Item = &Value> {
    text["runs"].as_array().into_iter().flatten()
}

pub(super) fn plain(text: &Value) -> Option<String> {
    let joined: String = runs(text).filter_map(|run| run["text"].as_str()).collect();
    let joined = match joined.as_str() {
        "" => text["simpleText"].as_str().unwrap_or_default(),
        joined => joined,
    };
    let trimmed = joined.trim().trim_start_matches(SEPARATOR).trim_start();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

pub(super) fn browse(endpoint: &Value) -> Option<PageLink> {
    let browse = &endpoint["browseEndpoint"];
    Some(PageLink {
        id: browse_id(&browse["browseId"])?,
        params: browse["params"].as_str().map(str::to_owned),
    })
}

pub(super) fn browse_id(id: &Value) -> Option<PageId> {
    PageId::parse(id.as_str()?)
}

pub(super) fn named(run: &Value) -> Option<Named> {
    Some(Named {
        name: run["text"].as_str()?.trim().to_owned(),
        page: browse(&run["navigationEndpoint"]).map(|link| link.id),
    })
}

pub(super) fn cover(thumbnail: &Value) -> Option<Cover> {
    let renderer = ["musicThumbnailRenderer", "croppedSquareThumbnailRenderer"]
        .iter()
        .find_map(|name| thumbnail.get(name));
    let largest = renderer.map_or(thumbnail, |renderer| &renderer["thumbnail"])["thumbnails"]
        .as_array()?
        .last()?;
    let url: Url = largest["url"].as_str()?.parse().ok()?;
    (url.scheme() == "https").then(|| Cover::new(url))
}

pub(super) fn is_explicit(badges: &Value) -> bool {
    badges.as_array().into_iter().flatten().any(|badge| {
        badge["musicInlineBadgeRenderer"]["icon"]["iconType"] == "MUSIC_EXPLICIT_BADGE"
    })
}

pub(super) fn clock(text: &str) -> Option<Duration> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if !(2..=3).contains(&parts.len()) {
        return None;
    }
    parts
        .into_iter()
        .try_fold(0u64, |seconds, part| {
            let is_number = matches!(part.len(), 1..=3) && part.bytes().all(|b| b.is_ascii_digit());
            Some(seconds * 60 + is_number.then(|| part.parse::<u64>().ok())??)
        })
        .map(Duration::from_secs)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Details {
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub duration: Option<Duration>,
    pub notes: Vec<String>,
}

impl Details {
    pub(super) fn read<'a>(texts: impl IntoIterator<Item = &'a Value>) -> Self {
        let mut details = Self::default();
        for text in texts {
            let runs: Vec<&Value> = runs(text).collect();
            for group in runs.split(|run| is_separator(run)) {
                details.add(group);
            }
        }
        details
    }

    fn add(&mut self, group: &[&Value]) {
        let people = || {
            let names = group.iter().filter(|run| !is_joint(run));
            names.filter_map(|run| named(run)).collect::<Vec<_>>()
        };
        match group.iter().find_map(|run| linked_to(run)) {
            Some(Target::Artist) => self.artists.extend(people()),
            Some(Target::Album) => self.album = people().into_iter().next(),
            _ => {
                let text: String = group
                    .iter()
                    .filter_map(|run| run["text"].as_str())
                    .collect();
                match clock(&text) {
                    Some(duration) => self.duration = Some(duration),
                    None if text.trim().is_empty() => {}
                    None => self.notes.push(text.trim().to_owned()),
                }
            }
        }
    }

    pub(super) fn take_unlinked_artist(&mut self) {
        if !self.artists.is_empty() {
            return;
        }
        if let Some(at) = self.notes.iter().rposition(|note| !is_count(note)) {
            self.artists.push(Named {
                name: self.notes.remove(at),
                page: None,
            });
        }
    }

    pub(super) fn note(&self) -> Option<String> {
        (!self.notes.is_empty()).then(|| self.notes.join(" • "))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Artist,
    Album,
    Other,
}

fn linked_to(run: &Value) -> Option<Target> {
    let page = browse(&run["navigationEndpoint"])?.id;
    let is = |prefixes: &[&str]| prefixes.iter().any(|p| page.as_str().starts_with(p));
    Some(
        if is(&["UC", "MPLA", "FEmusic_library_privately_owned_artist"]) {
            Target::Artist
        } else if is(&["MPREb_", "MPSP", "FEmusic_library_privately_owned_release"]) {
            Target::Album
        } else {
            Target::Other
        },
    )
}

fn is_separator(run: &Value) -> bool {
    run["text"].as_str().is_some_and(|t| t.trim() == SEPARATOR)
}

fn is_joint(run: &Value) -> bool {
    let text = run["text"].as_str().unwrap_or_default();
    let unlinked = run.get("navigationEndpoint").is_none();
    unlinked && text.ends_with(' ') && text.starts_with([' ', ','])
}

fn is_count(text: &str) -> bool {
    text.starts_with(char::is_numeric) && text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn linked(text: &str, page: &str) -> Value {
        json!({"text": text, "navigationEndpoint": {"browseEndpoint": {"browseId": page}}})
    }

    fn names(details: &Details) -> Vec<&str> {
        details.artists.iter().map(|a| a.name.as_str()).collect()
    }

    #[test]
    fn clocks_become_durations() {
        assert_eq!(clock("3:43"), Some(Duration::from_secs(223)));
        assert_eq!(clock("1:02:03"), Some(Duration::from_secs(3723)));
        for not_a_clock in ["", "3", "3:", ":43", "3:4x", "+3:40", "1:2:3:4", "99999:00"] {
            assert_eq!(clock(not_a_clock), None, "{not_a_clock}");
        }
    }

    #[test]
    fn a_line_is_split_into_artists_album_and_duration() {
        let text = json!({"runs": [
            {"text": "Song"}, {"text": " • "},
            linked("Ada", "UC1"), {"text": ", "}, {"text": "Bo"}, {"text": " & "}, linked("Cy", "UC2"),
            {"text": " • "}, linked("Night", "MPREb_1"), {"text": " • "}, {"text": "3:43"},
        ]});
        let details = Details::read([&text]);
        assert_eq!(names(&details), ["Ada", "Bo", "Cy"]);
        assert_eq!(details.album.as_ref().unwrap().name, "Night");
        assert_eq!(details.duration, Some(Duration::from_secs(223)));
        assert_eq!(details.notes, ["Song"]);
    }

    #[test]
    fn an_artist_without_a_page_is_found_between_the_notes() {
        let text = |parts: &[&str]| json!({"runs": parts.iter().map(|t| json!({"text": t})).collect::<Vec<_>>()});
        for parts in [
            &["Song", " • ", "Ada", " • ", "165M views"][..],
            &["Ada", " • ", "2 plays"][..],
        ] {
            let mut details = Details::read([&text(parts)]);
            details.take_unlinked_artist();
            assert_eq!(names(&details), ["Ada"], "{parts:?}");
        }
        let mut details = Details::read([&text(&["165M views"])]);
        details.take_unlinked_artist();
        assert!(details.artists.is_empty());
    }

    #[test]
    fn covers_come_only_over_https() {
        let cover =
            |url: &str| cover(&json!({"thumbnails": [{"url": "https://a.b/1"}, {"url": url}]}));
        assert!(cover("https://lh3.googleusercontent.com/x=w60").is_some());
        assert!(cover("http://lh3.googleusercontent.com/x").is_none());
        assert!(cover("//lh3.googleusercontent.com/x").is_none());
        assert!(super::cover(&json!({"thumbnails": []})).is_none());
    }
}
