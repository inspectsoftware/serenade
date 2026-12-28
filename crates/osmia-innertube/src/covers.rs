use bytes::Bytes;
use osmia_core::catalogue::Cover;
use osmia_net::{Call, Net, NetError};

pub async fn load(net: &Net, cover: &Cover, pixels: u32) -> Result<Bytes, NetError> {
    let answer = net.send(Call::get(cover.sized(pixels))).await?;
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
