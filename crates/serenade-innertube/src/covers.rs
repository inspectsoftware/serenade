use std::sync::Arc;

use bytes::Bytes;
use serenade_core::catalogue::Cover;
use serenade_net::{Call, Net, NetError};
use serenade_store::CoverStore;
use tokio::task::spawn_blocking;
use url::Url;

const SAVED_PIXELS: u32 = 544;

/// Keeps a cover in the size that is good for everything, for listening without internet.
pub async fn save(net: &Net, covers: &Arc<CoverStore>, cover: &Cover) -> Result<(), NetError> {
    let url = cover.sized(SAVED_PIXELS);
    let (known, address) = (covers.clone(), url.clone());
    let is_saved = spawn_blocking(move || known.is_saved(&address)).await;
    if is_saved.unwrap_or_default() {
        return Ok(());
    }
    let picture = load(net, covers, cover, SAVED_PIXELS).await?;
    let covers = covers.clone();
    let _ = spawn_blocking(move || {
        if let Err(error) = covers.save(&url, &picture) {
            tracing::warn!(%error, "a cover was not saved");
        }
    })
    .await;
    Ok(())
}

pub async fn keep_only(covers: &Arc<CoverStore>, needed: Vec<Cover>) {
    let covers = covers.clone();
    let _ = spawn_blocking(move || {
        let needed: Vec<_> = needed.iter().map(|it| it.sized(SAVED_PIXELS)).collect();
        if let Err(error) = covers.keep_only_saved(needed.iter()) {
            tracing::warn!(%error, "covers of removed songs were not deleted");
        }
    })
    .await;
}

pub async fn load(
    net: &Net,
    covers: &Arc<CoverStore>,
    cover: &Cover,
    pixels: u32,
) -> Result<Bytes, NetError> {
    let url = cover.sized(pixels);
    let known = covers.clone();
    let (address, saved) = (url.clone(), cover.sized(SAVED_PIXELS));
    let look = move || known.get(&address).or_else(|| known.saved(&saved));
    if let Ok(Some(picture)) = spawn_blocking(look).await {
        return Ok(picture);
    }
    let picture = match (fetch(net, url.clone()).await, cover.always_there()) {
        (Err(NetError::Status(404)), Some(spare)) => fetch(net, spare).await?,
        (picture, _) => picture?,
    };
    let (covers, bytes) = (covers.clone(), picture.clone());
    spawn_blocking(move || {
        if let Err(error) = covers.put(&url, &bytes) {
            tracing::warn!(%error, "a cover was not kept");
        }
    });
    Ok(picture)
}

async fn fetch(net: &Net, url: Url) -> Result<Bytes, NetError> {
    let answer = net.send(Call::get(url)).await?;
    let is_picture = answer
        .headers
        .get("content-type")
        .and_then(|kind| kind.to_str().ok())
        .is_some_and(|kind| kind.starts_with("image/"));
    if is_picture {
        Ok(answer.body)
    } else {
        Err(NetError::Unreadable)
    }
}
