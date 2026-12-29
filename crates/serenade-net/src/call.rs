use std::time::Duration;

use bytes::Bytes;
use reqwest::{
    Method,
    header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue},
};
use url::{Url, form_urlencoded};

use crate::NetError;

pub const BROWSER: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);
const LARGEST_ANSWER: usize = 32 << 20;

#[derive(Clone)]
pub struct Call {
    pub(crate) method: Method,
    pub(crate) url: Url,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
    pub(crate) timeout: Duration,
    pub(crate) repeatable: bool,
    pub(crate) at_most: usize,
    pub(crate) wants_refusals: bool,
}

impl Call {
    pub fn get(url: Url) -> Self {
        Self {
            method: Method::GET,
            url,
            headers: HeaderMap::new(),
            body: Bytes::new(),
            timeout: DEFAULT_TIMEOUT,
            repeatable: true,
            at_most: LARGEST_ANSWER,
            wants_refusals: false,
        }
    }

    pub fn post_json(url: Url, body: &serde_json::Value) -> Self {
        Self::post_text(url, body.to_string())
    }

    pub fn post_text(url: Url, body: impl Into<Bytes>) -> Self {
        Self::post(url, body.into(), "application/json")
    }

    pub fn post_form<'a>(url: Url, fields: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        let mut form = form_urlencoded::Serializer::new(String::new());
        let body = form.extend_pairs(fields).finish();
        Self::post(url, body.into(), "application/x-www-form-urlencoded")
    }

    fn post(url: Url, body: Bytes, content: &'static str) -> Self {
        let mut call = Self::get(url);
        call.method = Method::POST;
        call.body = body;
        call.headers
            .insert(CONTENT_TYPE, HeaderValue::from_static(content));
        call
    }

    pub fn url(&self) -> &Url {
        &self.url
    }

    pub fn header(self, name: &'static str, value: &str) -> Result<Self, NetError> {
        self.with_header(name, value, false)
    }

    pub fn secret_header(self, name: &'static str, value: &str) -> Result<Self, NetError> {
        self.with_header(name, value, true)
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn at_most(mut self, bytes: usize) -> Self {
        self.at_most = bytes;
        self
    }

    /// Hands back what the server says with a status between 400 and 499, too.
    pub fn with_refusals(mut self) -> Self {
        self.wants_refusals = true;
        self
    }

    pub fn only_once(mut self) -> Self {
        self.repeatable = false;
        self
    }

    fn with_header(
        mut self,
        name: &'static str,
        value: &str,
        secret: bool,
    ) -> Result<Self, NetError> {
        let mut value = HeaderValue::from_str(value).map_err(|_| NetError::Unreadable)?;
        value.set_sensitive(secret);
        self.headers.insert(HeaderName::from_static(name), value);
        Ok(self)
    }
}
