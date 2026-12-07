//! Fake transport shared by the offline tests: canned replies in order, every request recorded.
#![allow(dead_code)]

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use onlineproxy_rs_api::{
    BlockingTransport, BoxFuture, Error, HttpRequest, HttpResponse, Method, Result, Transport,
};
use serde_json::Value;

/// A canned answer.
pub enum Reply {
    Http(HttpResponse),
    Fail(Error),
}

/// `200` with this JSON.
pub fn ok(json: Value) -> Reply {
    status(200, json)
}

/// `status` with this JSON.
pub fn status(status: u16, json: Value) -> Reply {
    Reply::Http(HttpResponse::new(status, json.to_string()))
}

/// `status` with a raw body.
pub fn raw(status: u16, body: &str) -> Reply {
    Reply::Http(HttpResponse::new(status, body))
}

/// `204` without a body.
pub fn no_content() -> Reply {
    Reply::Http(HttpResponse::new(204, Vec::new()))
}

/// A transport error as a network failure would give.
pub fn network_error(message: &str) -> Reply {
    Reply::Fail(Error::Transport {
        message: message.into(),
        status: None,
        body: String::new(),
    })
}

/// One recorded request, decoded.
#[derive(Debug, Clone)]
pub struct Call {
    pub method: Method,
    pub url: reqwest::Url,
    pub headers: HashMap<String, String>,
    pub body: Option<Value>,
    pub timeout: std::time::Duration,
}

impl Call {
    /// Path relative to the fake base `https://api.test/api/`.
    pub fn path(&self) -> &str {
        self.url
            .path()
            .strip_prefix("/api/")
            .unwrap_or(self.url.path())
    }

    /// Query pairs in order (repeated keys stay).
    pub fn query(&self) -> Vec<(String, String)> {
        self.url.query_pairs().into_owned().collect()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }
}

#[derive(Clone, Default)]
pub struct Fake {
    replies: Arc<Mutex<VecDeque<Reply>>>,
    calls: Arc<Mutex<Vec<Call>>>,
}

impl Fake {
    pub fn new(replies: Vec<Reply>) -> Self {
        Self {
            replies: Arc::new(Mutex::new(replies.into())),
            calls: Arc::default(),
        }
    }

    pub fn calls(&self) -> Vec<Call> {
        self.calls.lock().unwrap().clone()
    }

    /// The only request made; fails when there were more or none.
    pub fn last(&self) -> Call {
        let calls = self.calls();
        assert_eq!(calls.len(), 1, "expected 1 request, got {calls:?}");
        calls[0].clone()
    }

    fn answer(&self, request: HttpRequest) -> Result<HttpResponse> {
        let url = reqwest::Url::parse(&request.url).expect("absolute URL");
        self.calls.lock().unwrap().push(Call {
            method: request.method,
            url,
            headers: request.headers.into_iter().collect(),
            body: request
                .body
                .map(|b| serde_json::from_str(&b).expect("JSON body")),
            timeout: request.timeout,
        });
        let reply = self
            .replies
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| panic!("unexpected request {}", request.url));
        match reply {
            Reply::Http(response) => Ok(response),
            Reply::Fail(error) => Err(error),
        }
    }
}

impl Transport for Fake {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>> {
        let answer = self.answer(request);
        Box::pin(async move { answer })
    }
}

impl BlockingTransport for Fake {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.answer(request)
    }
}

/// Async client on a fake answering `replies`.
#[cfg(feature = "async")]
pub fn client(replies: Vec<Reply>) -> (onlineproxy_rs_api::Client, Fake) {
    let fake = Fake::new(replies);
    let client = onlineproxy_rs_api::ClientBuilder::new()
        .api_key("test-key")
        .base_url("https://api.test/api/")
        .build_with(fake.clone())
        .unwrap();
    (client, fake)
}

/// Blocking client on a fake answering `replies`.
#[cfg(feature = "blocking")]
pub fn blocking(replies: Vec<Reply>) -> (onlineproxy_rs_api::blocking::Client, Fake) {
    let fake = Fake::new(replies);
    let client = onlineproxy_rs_api::ClientBuilder::new()
        .api_key("test-key")
        .base_url("https://api.test/api/")
        .build_blocking_with(fake.clone())
        .unwrap();
    (client, fake)
}

/// A capture from `spec/captures/` (sanitized real answers), copied to `tests/fixtures/`.
pub fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

/// Expected query pairs.
pub fn q(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// A typed value as JSON, for comparing with fixtures.
pub fn js<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap()
}

/// `country` as a one-country filter.
pub fn country(code: &str) -> onlineproxy_rs_api::types::ProxyFilter {
    onlineproxy_rs_api::types::ProxyFilter {
        geo_country: vec![code.into()],
        ..Default::default()
    }
}
