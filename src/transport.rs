//! The HTTP boundary: one request in, status + headers + body out.
//!
//! The default transports are [`reqwest::Client`] (async) and `reqwest::blocking::Client` (feature
//! `blocking`); pass your own (a proxy, custom TLS, a fake in tests) to
//! [`ClientBuilder::build_with`](crate::ClientBuilder::build_with) /
//! [`ClientBuilder::build_blocking_with`](crate::ClientBuilder::build_blocking_with).

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use crate::error::{Error, Result};

/// HTTP method of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    /// Reads and `rotate?token=`.
    Get,
    /// Purchases, rotations, recoveries, feedback.
    Post,
    /// Updates of a proxy / order and the fingerprint.
    Put,
}

impl Method {
    /// `GET`, `POST` or `PUT`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
        }
    }
}

/// A fully built request: the transport only has to send it.
#[derive(Debug, Clone, PartialEq)]
pub struct HttpRequest {
    /// GET, POST or PUT.
    pub method: Method,
    /// Absolute URL with the query string.
    pub url: String,
    /// Headers (`Accept`, `User-Agent`, `Authorization` when sent, `Content-Type` with a body).
    pub headers: Vec<(String, String)>,
    /// JSON body.
    pub body: Option<String>,
    /// Per-request timeout from [`ClientBuilder::timeout`](crate::ClientBuilder::timeout).
    pub timeout: Duration,
}

/// What came back: the client parses it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HttpResponse {
    /// HTTP status code.
    pub status: u16,
    /// Response headers (any case; looked up case-insensitively). The client reads `Retry-After`,
    /// `Content-Type` and `Content-Disposition`.
    pub headers: Vec<(String, String)>,
    /// Raw body (JSON, or a file for `vpn-config`).
    pub body: Vec<u8>,
}

impl HttpResponse {
    /// A response with a body and no headers.
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: body.into(),
        }
    }

    /// Add a header.
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    /// First value of header `name`, case-insensitive.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Boxed future returned by [`Transport::send`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Async transport. Failures are [`Error::Transport`] with `status: None`.
pub trait Transport: Send + Sync + 'static {
    /// Send `request`, honouring `request.timeout`.
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>>;
}

/// Blocking transport. Failures are [`Error::Transport`] with `status: None`.
pub trait BlockingTransport: Send + Sync + 'static {
    /// Send `request`, honouring `request.timeout`.
    fn send(&self, request: HttpRequest) -> Result<HttpResponse>;
}

fn reqwest_error(error: &reqwest::Error, timeout: Duration) -> Error {
    if error.is_timeout() {
        Error::transport(format!("Request timed out after {timeout:?}"), None, b"")
    } else {
        Error::transport(format!("Network error: {error}"), None, b"")
    }
}

fn headers_of(map: &reqwest::header::HeaderMap) -> Vec<(String, String)> {
    map.iter()
        .filter_map(|(k, v)| Some((k.as_str().to_string(), v.to_str().ok()?.to_string())))
        .collect()
}

#[cfg(feature = "async")]
impl Transport for reqwest::Client {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse>> {
        Box::pin(async move {
            let timeout = request.timeout;
            let mut builder = match request.method {
                Method::Get => self.get(&request.url),
                Method::Post => self.post(&request.url),
                Method::Put => self.put(&request.url),
            }
            .timeout(timeout);
            for (name, value) in &request.headers {
                builder = builder.header(name, value);
            }
            if let Some(body) = request.body {
                builder = builder.body(body);
            }
            let response = builder
                .send()
                .await
                .map_err(|e| reqwest_error(&e, timeout))?;
            let status = response.status().as_u16();
            let headers = headers_of(response.headers());
            let body = response
                .bytes()
                .await
                .map_err(|e| reqwest_error(&e, timeout))?;
            Ok(HttpResponse {
                status,
                headers,
                body: body.to_vec(),
            })
        })
    }
}

#[cfg(feature = "blocking")]
impl BlockingTransport for reqwest::blocking::Client {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        let timeout = request.timeout;
        let mut builder = match request.method {
            Method::Get => self.get(&request.url),
            Method::Post => self.post(&request.url),
            Method::Put => self.put(&request.url),
        }
        .timeout(timeout);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        let response = builder.send().map_err(|e| reqwest_error(&e, timeout))?;
        let status = response.status().as_u16();
        let headers = headers_of(response.headers());
        let body = response.bytes().map_err(|e| reqwest_error(&e, timeout))?;
        Ok(HttpResponse {
            status,
            headers,
            body: body.to_vec(),
        })
    }
}
