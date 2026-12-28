mod player;

use std::time::SystemTime;

use osmia_net::{Answer, Call, Net, NetError};
use serde_json::{Value, json};
use url::Url;

pub use player::player;

use crate::{Session, TubeError};

pub const ORIGIN: &str = "https://music.youtube.com";

struct WebClient {
    name: &'static str,
    id: &'static str,
    version: &'static str,
    user_agent: &'static str,
}

const WEB_REMIX: WebClient = WebClient {
    name: "WEB_REMIX",
    id: "67",
    version: "1.20261213.16.00",
    user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36",
};

pub async fn account_menu(net: &Net, session: &Session) -> Result<Value, TubeError> {
    signed_post(net, session, "account/account_menu", json!({})).await
}

pub async fn browse(net: &Net, session: &Session, page: &str) -> Result<Value, TubeError> {
    signed_post(net, session, "browse", json!({ "browseId": page })).await
}

async fn signed_post(
    net: &Net,
    session: &Session,
    endpoint: &str,
    mut body: Value,
) -> Result<Value, TubeError> {
    body["context"] = json!({
        "client": {
            "clientName": WEB_REMIX.name,
            "clientVersion": WEB_REMIX.version,
            "hl": "en",
        }
    });
    let url = Url::parse(&format!(
        "{ORIGIN}/youtubei/v1/{endpoint}?prettyPrint=false"
    ))
    .expect("the endpoint names are fixed");
    let call = Call::post_json(url, &body)
        .header("x-youtube-client-name", WEB_REMIX.id)?
        .header("x-youtube-client-version", WEB_REMIX.version)?;
    Ok(signed(net, session, call).await?.json()?)
}

pub(crate) async fn signed(net: &Net, session: &Session, call: Call) -> Result<Answer, TubeError> {
    let call = session
        .sign(call, SystemTime::now())?
        .header("user-agent", WEB_REMIX.user_agent)?;
    Ok(net.send(call).await?)
}

pub async fn piece(net: &Net, url: &Url, from: u64, length: u64) -> Result<Answer, NetError> {
    let mut url = url.clone();
    url.query_pairs_mut()
        .append_pair("range", &format!("{from}-{}", from + length - 1));
    net.send(Call::get(url).header("user-agent", WEB_REMIX.user_agent)?)
        .await
}
