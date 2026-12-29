use axum::{
    extract::{Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use sha2::{Digest, Sha256};
use url::form_urlencoded;

use super::{Counter, Door};

const PAGE_RULES: &str = "default-src 'none'; script-src 'unsafe-inline'; \
    style-src 'unsafe-inline'; img-src 'self'; connect-src 'self'; \
    base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Tells the listener's own programs from websites that try the same address.
pub struct Key {
    hosts: [String; 2],
    origins: [String; 2],
    token: [u8; 32],
}

impl Key {
    pub fn to(door: &Door) -> Self {
        let hosts = ["127.0.0.1", "localhost"].map(|name| format!("{name}:{}", door.port));
        Self {
            origins: hosts.clone().map(|host| format!("http://{host}")),
            hosts,
            token: digest(&door.token),
        }
    }

    fn refuses(&self, headers: &HeaderMap, query: &str) -> Option<StatusCode> {
        let is_one_of = |name, known: &[String]| {
            let mut values = headers.get_all(name).iter();
            let value = values.next().and_then(|value| value.to_str().ok());
            values.next().is_none() && value.is_some_and(|value| known.iter().any(|it| it == value))
        };
        let is_foreign = !is_one_of(header::HOST, &self.hosts)
            || (headers.contains_key(header::ORIGIN) && !is_one_of(header::ORIGIN, &self.origins));
        if is_foreign {
            return Some(StatusCode::FORBIDDEN);
        }
        let header = headers.get(header::AUTHORIZATION);
        let in_header = header
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.strip_prefix("Bearer "));
        let in_query = form_urlencoded::parse(query.as_bytes())
            .find_map(|(name, value)| (name == "token").then_some(value));
        let known = in_header
            .map(digest)
            .or(in_query.map(|token| digest(&token)));
        (known != Some(self.token)).then_some(StatusCode::UNAUTHORIZED)
    }
}

fn digest(token: &str) -> [u8; 32] {
    Sha256::digest(token).into()
}

pub async fn guard(State(counter): State<Counter>, request: Request, next: Next) -> Response {
    let query = request.uri().query().unwrap_or_default();
    let refused = counter.key.refuses(request.headers(), query);
    let mut response = match refused {
        Some(why) => why.into_response(),
        None => next.run(request).await,
    };
    let rules = [
        (header::CACHE_CONTROL, "no-store"),
        (header::CONTENT_SECURITY_POLICY, PAGE_RULES),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    for (name, rule) in rules {
        let rule = HeaderValue::from_static(rule);
        response.headers_mut().insert(name, rule);
    }
    response
}
