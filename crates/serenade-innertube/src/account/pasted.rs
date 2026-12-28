use serenade_core::{Cookie, Token};

use super::CookieJar;

const LONGEST: usize = 64 << 10;

#[derive(Debug, PartialEq, Eq)]
pub struct Pasted {
    pub jar: CookieJar,
    pub auth_user: u32,
}

impl Pasted {
    /// Reads request headers as browsers copy them: one per line, name and value on
    /// separate lines, or as a `curl` command.
    pub fn read(text: &str) -> Option<Self> {
        if text.len() > LONGEST {
            return None;
        }
        let cookies = header(text, "cookie").or_else(|| curl_cookies(text))?;
        let jar = CookieJar::new(cookies.split(';').filter_map(cookie).collect());
        let auth_user = header(text, "x-goog-authuser").and_then(|user| user.parse().ok());
        jar.is_signed_in().then(|| Self {
            jar,
            auth_user: auth_user.unwrap_or_default(),
        })
    }
}

fn header<'a>(text: &'a str, wanted: &str) -> Option<&'a str> {
    let mut lines = text.lines().map(unquoted);
    while let Some(line) = lines.next() {
        let start = line.get(..wanted.len()).unwrap_or_default();
        if !start.eq_ignore_ascii_case(wanted) {
            continue;
        }
        let rest = line[wanted.len()..].trim_start();
        if let Some(value) = rest.strip_prefix(':') {
            let value = value.trim();
            return Some(value)
                .filter(|value| !value.is_empty())
                .or(lines.next());
        }
        if rest.is_empty() {
            return lines.next();
        }
    }
    None
}

fn unquoted(line: &str) -> &str {
    let line = line.trim().trim_end_matches(['\\', '^']).trim_end();
    let line = line.strip_prefix("-H").unwrap_or(line).trim_start();
    line.trim_matches(['\'', '"', '^'])
}

fn curl_cookies(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find_map(|line| {
        let after = ["-b ", "--cookie "]
            .iter()
            .find_map(|option| line.strip_prefix(option))?;
        Some(unquoted(after))
    })
}

fn cookie(part: &str) -> Option<Cookie> {
    let (name, value) = part.trim().split_once('=')?;
    Some(Cookie {
        name: name.to_owned(),
        value: Token::new(value),
        domain: ".youtube.com".to_owned(),
        path: "/".to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COOKIES: &str = "VISITOR_INFO1_LIVE=x; SAPISID=abc/def; SID=g.a=b";

    fn read(text: &str) -> Option<(Vec<String>, u32)> {
        let pasted = Pasted::read(text)?;
        let names = pasted.jar.cookies().iter().map(|it| it.name.clone());
        Some((names.collect(), pasted.auth_user))
    }

    #[test]
    fn headers_are_read_the_way_each_browser_copies_them() {
        let all = ["VISITOR_INFO1_LIVE", "SAPISID", "SID"].map(str::to_owned);
        for text in [
            format!(
                "POST /youtubei/v1/browse HTTP/3\nAccept: */*\nCookie: {COOKIES}\nX-Goog-AuthUser: 2\n"
            ),
            format!(":authority\nmusic.youtube.com\ncookie\n{COOKIES}\nx-goog-authuser\n2\n"),
            format!("cookie:\n{COOKIES}\nx-goog-authuser:\n2"),
            format!(
                "curl 'https://music.youtube.com/' \\\n  -H 'accept: */*' \\\n  -b '{COOKIES}' \\\n  -H 'x-goog-authuser: 2' \\\n"
            ),
            format!(
                "curl ^\"https://music.youtube.com/^\" ^\n  -H ^\"cookie: {COOKIES}^\" ^\n  -H ^\"x-goog-authuser: 2^\" ^"
            ),
        ] {
            assert_eq!(read(&text), Some((all.to_vec(), 2)), "{text}");
        }
    }

    #[test]
    fn a_value_keeps_its_own_equals_signs() {
        let pasted = Pasted::read(&format!("cookie: {COOKIES}")).unwrap();
        assert_eq!(pasted.jar.cookies()[2].value.expose(), "g.a=b");
        assert_eq!(pasted.auth_user, 0);
    }

    #[test]
    fn other_text_is_refused() {
        for text in [
            "",
            "hello",
            "cookie:",
            "cookie: SOCS=CAI",
            "cookie-policy: x",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
        assert_eq!(
            read(&format!("cookie: SAPISID={}", "x".repeat(LONGEST))),
            None
        );
    }
}
