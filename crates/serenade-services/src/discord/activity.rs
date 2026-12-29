use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use serenade_core::{
    broadcast::{Broadcast, Place},
    link,
    settings::DiscordChoice,
};

const LISTENING: u8 = 2;
const NAMED_BY_DETAILS: u8 = 2;
const COVER_PIXELS: u32 = 512;
const LONGEST_TEXT: usize = 128;
const LONGEST_URL: usize = 256;
const SHORTEST_TEXT: usize = 2;
const INVISIBLE_LETTER: char = '\u{3164}';
const BUTTON: &str = "Listen on YouTube Music";

/// What Discord shows below the name of the listener.
#[derive(Clone, Debug, PartialEq)]
pub struct Activity {
    title: String,
    artists: Option<String>,
    album: Option<String>,
    cover: Option<String>,
    link: Option<String>,
    times: Option<(Place, Duration)>,
}

impl Activity {
    /// Nothing while nothing plays or nobody may know it.
    pub fn of(broadcast: &Broadcast, choice: DiscordChoice) -> Option<Self> {
        let is_shown = choice.is_on && broadcast.is_playing && !broadcast.is_private;
        let song = broadcast.song.as_ref().filter(|_| is_shown)?;
        let artists: Vec<_> = song.artists.iter().map(|it| it.name.as_str()).collect();
        let artists = (choice.shows_artist && !artists.is_empty()).then(|| artists.join(", "));
        let cover = song.cover.as_ref().filter(|_| choice.shows_cover);
        let album = song.album.as_ref().filter(|_| choice.shows_cover);
        let length = broadcast.length.filter(|_| choice.shows_time);
        let is_moving = broadcast.place.rate > 0.0;
        Some(Self {
            title: song.title.clone(),
            artists,
            album: album.map(|album| album.name.clone()),
            cover: cover
                .map(|cover| cover.sized(COVER_PIXELS).to_string())
                .filter(|url| url.starts_with("https://") && url.len() <= LONGEST_URL),
            link: choice.shows_link.then(|| link::to_song(&song.id)),
            times: length
                .filter(|_| is_moving)
                .map(|length| (broadcast.place, length)),
        })
    }

    pub fn to_json(&self) -> Value {
        let mut shown = json!({
            "type": LISTENING,
            "status_display_type": NAMED_BY_DETAILS,
            "details": fitting(&self.title),
            "instance": false,
        });
        if let Some(artists) = &self.artists {
            shown["state"] = fitting(artists).into();
        }
        if let Some(link) = &self.link {
            shown["details_url"] = link.as_str().into();
            shown["buttons"] = json!([{ "label": BUTTON, "url": link }]);
        }
        if let Some(cover) = &self.cover {
            shown["assets"] = json!({ "large_image": cover });
            if let Some(album) = &self.album {
                shown["assets"]["large_text"] = fitting(album).into();
            }
        }
        if let Some((place, length)) = self.times {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            let at = place.on(Instant::now()).min(length);
            let start = now.saturating_sub(at.div_f64(place.rate));
            let end = now + (length - at).div_f64(place.rate);
            shown["timestamps"] = json!({
                "start": start.as_millis() as u64,
                "end": end.as_millis() as u64,
            });
        }
        shown
    }
}

fn fitting(text: &str) -> String {
    let text = text.trim();
    let letters = text.chars().count();
    if letters > LONGEST_TEXT {
        let kept = text.chars().take(LONGEST_TEXT - 1);
        return kept.chain(['…']).collect();
    }
    let missing = SHORTEST_TEXT.saturating_sub(letters);
    text.chars()
        .chain(std::iter::repeat_n(INVISIBLE_LETTER, missing))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_as_long_as_discord_wants_them() {
        assert_eq!(fitting(" Song "), "Song");
        assert_eq!(fitting("U").chars().count(), 2);
        assert_eq!(fitting("").chars().count(), 2);
        let long = fitting(&"ä".repeat(300));
        assert_eq!(long.chars().count(), LONGEST_TEXT);
        assert!(long.ends_with("ä…"));
        assert_eq!(fitting(&"ä".repeat(128)), "ä".repeat(128));
    }
}
