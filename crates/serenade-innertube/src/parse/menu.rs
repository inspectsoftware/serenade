use serde_json::Value;

use super::find_all;
use crate::TubeError;

pub fn is_signed_in(menu: &Value) -> Result<bool, TubeError> {
    if find_all(menu, "multiPageMenuRenderer").is_empty() {
        return Err(TubeError::Changed("the account menu is missing"));
    }
    Ok(!find_all(menu, "activeAccountHeaderRenderer").is_empty())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_a_menu_with_an_account_is_signed_in() {
        let menu = |inner| json!({"actions": [{"openPopupAction": {"popup": {"multiPageMenuRenderer": inner}}}]});
        let account = json!({"header": {"activeAccountHeaderRenderer": {}}});
        assert!(is_signed_in(&menu(account)).unwrap());
        assert!(!is_signed_in(&menu(json!({"sections": []}))).unwrap());
        assert!(is_signed_in(&json!({"responseContext": {}})).is_err());
    }
}
