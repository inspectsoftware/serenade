use serde_json::Value;
use serenade_core::{PageId, catalogue::UpNext};

use super::{
    find_all,
    item::queued,
    page::{block_name, continuation, list},
    text::browse,
};
use crate::TubeError;

const AUTOPLAY_PREVIEW: &str = "automixPreviewVideoRenderer";

pub fn up_next(answer: &Value) -> Result<UpNext, TubeError> {
    let panel = answer["continuationContents"]
        .get("playlistPanelContinuation")
        .or_else(|| {
            find_all(&answer["contents"], "playlistPanelRenderer")
                .into_iter()
                .next()
        })
        .ok_or(TubeError::Changed("the queue is missing"))?;
    let mut up_next = UpNext {
        songs: Vec::new(),
        current: 0,
        next: continuation(panel),
        lyrics: tab(answer, "MPLY"),
        related: tab(answer, "MPTR"),
        skipped: Vec::new(),
    };
    for block in list(&panel["contents"]) {
        let Some(song) = queued(block) else {
            if block.get(AUTOPLAY_PREVIEW).is_none() {
                up_next.skipped.push(block_name(block));
            }
            continue;
        };
        if find_all(block, "selected").iter().any(|s| **s == true) {
            up_next.current = up_next.songs.len();
        }
        up_next.songs.push(song);
    }
    Ok(up_next)
}

pub fn tab(answer: &Value, prefix: &str) -> Option<PageId> {
    find_all(&answer["contents"], "tabRenderer")
        .into_iter()
        .filter_map(|tab| browse(&tab["endpoint"]))
        .map(|link| link.id)
        .find(|id| id.as_str().starts_with(prefix))
}
