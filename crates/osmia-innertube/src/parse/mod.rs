mod item;
mod lyrics;
mod menu;
mod page;
mod player;
mod queue;
mod text;

use serde_json::Value;

pub use lyrics::{lyrics, lyrics_page};
pub use menu::is_signed_in;
pub use page::{has_videos, page, prefer_songs, resolved_page, search, suggestions};
pub use player::{AudioFormat, LockedUrl, PlayerAnswer};
pub use queue::up_next;

pub(crate) fn find_all<'a>(value: &'a Value, key: &str) -> Vec<&'a Value> {
    let mut found = Vec::new();
    collect(value, key, &mut found);
    found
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
