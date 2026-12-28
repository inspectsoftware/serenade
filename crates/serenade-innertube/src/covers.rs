use std::sync::Arc;

use bytes::Bytes;
use serenade_core::catalogue::Cover;
use serenade_net::{Call, Net, NetError};
use serenade_store::CoverStore;
use tokio::task::spawn_blocking;
use url::Url;

pub async fn load(
    net: &Net,
    covers: &Arc<CoverStore>,
    cover: &Cover,
    pixels: u32,
) -> Result<Bytes, NetError> {
    let url = cover.sized(pixels);
    let (known, address) = (covers.clone(), url.clone());
    if let Ok(Some(picture)) = spawn_blocking(move || known.get(&address)).await {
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
