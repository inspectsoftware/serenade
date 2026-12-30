mod channels;
mod item;
mod lyrics;
mod page;
mod player;
mod queue;
mod text;
mod ties;
mod youtube;

use serde_json::Value;

pub use channels::{active_channel, channels};
pub use lyrics::{lyrics, lyrics_page};
pub use page::{has_videos, page, prefer_songs, resolved_page, search, suggestions};
pub use player::{AudioFormat, LockedUrl, PlayerAnswer};
pub use queue::up_next;
pub use ties::opinion_of;
pub use youtube::{is_music, youtube_search};

pub(crate) fn find_all<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    collect(value, key, &mut found);
    found
}

/// The first text a person was meant to read, such as the reason of a refusal.
pub(crate) fn first_text(answer: &Value) -> Option<String> {
    ["responseText", "text", "dialogMessages"]
        .into_iter()
        .flat_map(|name| find_all(answer, name))
        .find_map(|found| text::plain(found).or_else(|| text::plain(&found[0])))
}

fn collect<'a>(value: &'a Value, key: &str, found: &mut Vec<&'a Value>) {
    match value {
        Value::Object(fields) => {
            for (name, inner) in fields {
                if name == key {
                    found.push(inner);
                }
                collect(inner, key, found);
            }
        }
        Value::Array(items) => items.iter().for_each(|item| collect(item, key, found)),
        _ => {}
    }
}
