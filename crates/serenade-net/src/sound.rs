use std::{ops::Range, time::Duration};

use bytes::Bytes;
use url::Url;

use crate::{BROWSER, Call, Net, NetError};

const SLOW_LINE: Duration = Duration::from_secs(120);

pub async fn piece(net: &Net, url: &Url, range: Range<u64>) -> Result<Bytes, NetError> {
    let mut url = url.clone();
    let last = range.end.saturating_sub(1);
    url.query_pairs_mut()
        .append_pair("range", &format!("{}-{last}", range.start));
    let call = Call::get(url)
        .header("user-agent", BROWSER)?
        .timeout(SLOW_LINE)
        .only_once();
    Ok(net.send(call).await?.body)
}
