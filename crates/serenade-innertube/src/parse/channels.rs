use serde_json::Value;
use serenade_core::account::Channel;
use url::Url;

use super::{
    find_all,
    text::{cover, plain},
};
use crate::TubeError;

/// The channels of a sign-in, from `account/accounts_list`.
pub fn channels(answer: &Value, auth_user: u32) -> Result<Vec<Channel>, TubeError> {
    let items = find_all(answer, "accountItem");
    let items = if items.is_empty() {
        find_all(answer, "accountItemRenderer")
    } else {
        items
    };
    if items.is_empty() {
        return Err(TubeError::Changed("the list of channels is missing"));
    }
    Ok(items
        .into_iter()
        .filter_map(|item| channel(item, auth_user))
        .collect())
}

/// The channel a request without a channel id speaks for, from `account/account_menu`.
pub fn active_channel(menu: &Value, auth_user: u32) -> Option<Channel> {
    let header = find_all(menu, "activeAccountHeaderRenderer")
        .into_iter()
        .next()?;
    let name = plain(&header["accountName"])?;
    let handle = plain(&header["channelHandle"]);
    Some(Channel {
        key: handle.clone().unwrap_or_else(|| name.clone()),
        name,
        handle,
        picture: cover(&header["accountPhoto"]),
        auth_user,
        page_id: None,
        is_selected: true,
    })
}

fn channel(item: &Value, auth_user: u32) -> Option<Channel> {
    if item["isDisabled"] == true {
        return None;
    }
    let name = plain(&item["accountName"])?;
    let handle = [&item["channelHandle"], &item["accountByline"]]
        .into_iter()
        .filter_map(plain)
        .find(|text| text.starts_with('@'));
    let link = find_all(item, "signinUrl").into_iter().find_map(|link| {
        Url::parse("https://www.youtube.com")
            .ok()?
            .join(link.as_str()?)
            .ok()
    });
    let asked = |name: &str| {
        let mut pairs = link.as_ref()?.query_pairs();
        let (_, value) = pairs.find(|(key, _)| key == name)?;
        Some(value.into_owned())
    };
    let page_id = find_all(item, "pageId")
        .into_iter()
        .find_map(|id| id.as_str().map(str::to_owned))
        .or_else(|| asked("pageid"));
    let identity = find_all(item, "datasyncIdToken")
        .into_iter()
        .find_map(|id| id.as_str());
    let key = identity
        .map(str::to_owned)
        .or_else(|| handle.clone())
        .unwrap_or_else(|| name.clone());
    Some(Channel {
        key,
        name,
        handle,
        picture: cover(&item["accountPhoto"]),
        auth_user: asked("authuser")
            .and_then(|user| user.parse().ok())
            .unwrap_or(auth_user),
        page_id,
        is_selected: item["isSelected"] == true,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(name: &str, tokens: Value, is_selected: bool) -> Value {
        json!({"accountItem": {
            "accountName": {"simpleText": name},
            "accountPhoto": {"thumbnails": [{"url": "https://yt3.ggpht.com/a=s108"}]},
            "accountByline": {"simpleText": "No subscribers"},
            "channelHandle": {"simpleText": format!("@{}", name.to_lowercase())},
            "isSelected": is_selected,
            "isDisabled": false,
            "serviceEndpoint": {"selectActiveIdentityEndpoint": {"supportedTokens": tokens}},
        }})
    }

    #[test]
    fn every_channel_knows_how_to_be_asked_for() {
        let answer = json!({"actions": [{"getMultiPageMenuAction": {"menu": {"contents": [
            item("Main", json!([
                {"accountSigninToken": {"signinUrl": "/signin?action_handle_signin=true&authuser=1"}},
                {"datasyncIdToken": {"datasyncIdToken": "1||"}},
            ]), false),
            item("Band", json!([
                {"pageIdToken": {"pageId": "777"}},
                {"accountSigninToken": {"signinUrl": "/signin?authuser=1&pageid=777"}},
                {"datasyncIdToken": {"datasyncIdToken": "777||1"}},
            ]), true),
        ]}}}]});
        let channels = channels(&answer, 3).unwrap();
        let known: Vec<_> = channels
            .iter()
            .map(|it| (it.key.as_str(), it.auth_user, it.page_id.as_deref()))
            .collect();
        assert_eq!(known, [("1||", 1, None), ("777||1", 1, Some("777"))]);
        assert_eq!(channels[1].handle.as_deref(), Some("@band"));
        assert!(channels[1].is_selected && channels[0].picture.is_some());
    }

    #[test]
    fn a_disabled_channel_is_not_offered() {
        let mut broken = item("Closed", json!([]), false);
        broken["accountItem"]["isDisabled"] = true.into();
        let answer = json!([broken, item("Open", json!([]), false)]);
        let channels = channels(&answer, 3).unwrap();
        assert_eq!(channels.len(), 1);
        assert_eq!(
            (channels[0].key.as_str(), channels[0].auth_user),
            ("@open", 3)
        );
        assert!(super::channels(&json!({"responseContext": {}}), 0).is_err());
    }

    #[test]
    fn the_menu_names_the_channel_in_use() {
        let menu = json!({"header": {"activeAccountHeaderRenderer": {
            "accountName": {"runs": [{"text": "Main"}]},
        }}});
        let channel = active_channel(&menu, 2).unwrap();
        assert_eq!((channel.key.as_str(), channel.auth_user), ("Main", 2));
        assert_eq!(active_channel(&json!({}), 0), None);
    }
}
