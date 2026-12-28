use std::fmt;

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::Cookie;

pub const PROTOCOL: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToHelper {
    Hello(u32),
    SignIn { title: String },
    Quit,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FromHelper {
    Hello(u32),
    MissingWebview,
    SignedIn { cookies: Vec<Cookie> },
    SignInRefused,
    SignInClosed,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UnknownMessage;

impl fmt::Display for UnknownMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the helper process sent or received an unknown message")
    }
}

impl std::error::Error for UnknownMessage {}

pub fn to_line(message: &impl Serialize) -> String {
    let mut line = serde_json::to_string(message).expect("helper messages are plain data");
    line.push('\n');
    line
}

pub fn from_line<T: DeserializeOwned>(line: &str) -> Result<T, UnknownMessage> {
    serde_json::from_str(line).map_err(|_| UnknownMessage)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Token;

    #[test]
    fn the_first_line_is_the_protocol_number() {
        assert_eq!(to_line(&ToHelper::Hello(PROTOCOL)), "{\"hello\":1}\n");
        assert_eq!(from_line("{\"hello\":1}"), Ok(FromHelper::Hello(1)));
    }

    #[test]
    fn messages_survive_the_way_through_the_pipe() {
        let message = FromHelper::SignedIn {
            cookies: vec![Cookie {
                name: "SAPISID".into(),
                value: Token::new("a/b\"c\n"),
                domain: ".youtube.com".into(),
                path: "/".into(),
            }],
        };
        let line = to_line(&message);
        assert_eq!(line.matches('\n').count(), 1);
        assert_eq!(from_line(&line), Ok(message));
        assert_eq!(from_line(&to_line(&ToHelper::Quit)), Ok(ToHelper::Quit));
    }

    #[test]
    fn a_broken_line_is_not_repeated_in_the_error() {
        let error = from_line::<FromHelper>("{\"signed_in\":{\"cookies\":\"planted-secret\"}}")
            .unwrap_err();
        assert!(!format!("{error} {error:?}").contains("planted-secret"));
    }
}
