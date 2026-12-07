//! A fake OnlineProxy API for your own tests: no network, token or money.
//!
//! [`MockOnlineProxy`] answers every operation the SDK calls like the real backend (shapes of the OpenAPI
//! specs, decimal-string money, the `{data: …}` wrappers, Laravel 401/404/422/429 bodies, `Retry-After`)
//! and keeps balance, offers with stock, orders (= proxies), rotation cooldowns, fingerprints,
//! recoveries, deferred orders, subscriptions and feedback. It is a [`Transport`](crate::Transport) and a
//! [`BlockingTransport`](crate::BlockingTransport) ([`MockOnlineProxy::transport`]), so `client()` /
//! `client_blocking()` give normal clients that never open a socket (feature `mock-transport`). With
//! feature `mock` it can also serve the same state over local HTTP ([`MockOnlineProxy::start`]) for code
//! that builds its own HTTP client.
//!
//! ```
//! # #[cfg(feature = "async")]
//! # async fn demo() -> onlineproxy_rs_api::Result<()> {
//! use onlineproxy_rs_api::ApiErrorKind;
//! use onlineproxy_rs_api::mock::{MockOnlineProxy, MockOptions};
//! use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};
//!
//! let mock = MockOnlineProxy::new(MockOptions { balance: "10.00".into(), ..MockOptions::default() });
//! let client = mock.client()?;
//!
//! let filters = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
//! let params = OrderProxyParams { filters, period: 1, price: "2.50".into() };
//! let proxy = client.client().order(&params).await?;
//! assert_eq!(mock.balance(), "7.50");
//!
//! let url = proxy.rotate_ip_url.unwrap();
//! client.client().rotate(&url).await?;
//! let error = client.client().rotate(&url).await.unwrap_err(); // 120 s cooldown
//! assert_eq!(error.kind(), Some(ApiErrorKind::RateLimit));
//! mock.advance_clock(120);
//! client.client().rotate(&url).await?;
//! # Ok(())
//! # }
//! ```
//!
//! Deterministic: ids, logins (`user1`), ports (`10001`), hosts (`proxy1.mock.invalid`) and rotation
//! tokens (`t` + 63 digits) come from one counter; time is a fixed epoch (2026-01-01T00:00:00Z) moved only
//! by [`MockOnlineProxy::advance_clock`]. Not modelled: showcases (`proxy_id` + `referrer_shop_id`), bonus
//! balances, deferred orders running after a top-up, background batch jobs (a batch buys at once),
//! another user's ids.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use serde_json::Value;

use crate::error::{Error, Result};
use crate::transport::{HttpRequest, HttpResponse};
use crate::types::ProxyType;

mod handlers;
#[cfg(feature = "mock")]
mod server;
mod state;

use handlers::{ROUTES, Reply, default_body};
use state::{Failure, MockState, from_cents, to_cents};
pub use state::{MOCK_EPOCH, MockOffer, MockOptions, MockOrder, MockRequest, default_offers};

/// Base URL of clients made by [`MockOnlineProxy::client`] on the in-process transport. Never contacted.
pub const MOCK_BASE_URL: &str = "https://mock.onlineproxy.invalid/api/";

/// The one lock around the state. Everything goes through [`Shared::with`].
#[derive(Clone)]
struct Shared(Arc<Mutex<MockState>>);

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut MockState) -> T) -> T {
        // A panic inside a caller cannot poison the state for the next requests.
        let mut guard: MutexGuard<'_, MockState> = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        f(&mut guard)
    }

    /// Answer one request: log → queued failure → route (unknown path: non-JSON 404; known path, other
    /// method: 405) → bearer token unless public (401) → handler.
    fn dispatch(&self, request: MockRequest) -> HttpResponse {
        self.with(|state| {
            state.requests.push(request.clone());
            if let Some(failure) = state.take_failure(&request.path) {
                if failure.transport {
                    return html(failure.status, "Mock transport failure");
                }
                let mut response = json_response(
                    failure.status,
                    &failure.body.unwrap_or_else(|| default_body(failure.status)),
                );
                if failure.status == 429 {
                    response = response.with_header("Retry-After", "60");
                }
                return response;
            }
            let mut known = false;
            for route in ROUTES {
                let Some(id) = route.matches(&request.path) else {
                    continue;
                };
                known = true;
                if !route.methods.contains(&request.method) {
                    continue;
                }
                let expected = format!("Bearer {}", state.options.api_key);
                if !route.public && request.header("authorization") != Some(expected.as_str()) {
                    return json_response(
                        401,
                        &serde_json::json!({ "message": "Unauthenticated." }),
                    );
                }
                return respond((route.handler)(state, &request, id));
            }
            if known {
                json_response(
                    405,
                    &serde_json::json!({ "message": "The method is not supported for this route." }),
                )
            } else {
                html(404, "Not Found")
            }
        })
    }
}

fn json_response(status: u16, body: &Value) -> HttpResponse {
    HttpResponse::new(status, body.to_string()).with_header("Content-Type", "application/json")
}

fn respond(reply: Reply) -> HttpResponse {
    let mut response = match (reply.status, reply.text, reply.json) {
        (204, _, _) => HttpResponse::new(204, Vec::new()),
        (status, Some(text), _) => HttpResponse::new(status, text),
        (status, None, json) => json_response(status, &json.unwrap_or(Value::Null)),
    };
    response.headers.extend(reply.headers);
    response
}

fn html(status: u16, text: &str) -> HttpResponse {
    HttpResponse::new(status, format!("<html><body>{status} {text}</body></html>"))
        .with_header("Content-Type", "text/html")
}

/// Path relative to `/api/` (the whole path when there is no `/api/`).
fn api_path(path: &str) -> &str {
    match path.find("/api/") {
        Some(at) => &path[at + 5..],
        None => path.trim_start_matches('/'),
    }
}

fn lowercase_headers<'a>(
    headers: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<String, String> {
    headers
        .into_iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.to_string()))
        .collect()
}

/// The in-process transport of a [`MockOnlineProxy`]: a [`Transport`](crate::Transport) and a
/// [`BlockingTransport`](crate::BlockingTransport) that answer from the mock's state. Cheap to clone;
/// clones share the state. Any base URL works.
#[derive(Clone)]
pub struct MockTransport(Shared);

impl fmt::Debug for MockTransport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockTransport").finish_non_exhaustive()
    }
}

impl MockTransport {
    fn answer(&self, request: HttpRequest) -> Result<HttpResponse> {
        let url = reqwest::Url::parse(&request.url).map_err(|e| {
            Error::transport(format!("Mock: bad URL {:?}: {e}", request.url), None, b"")
        })?;
        let mock_request = MockRequest::new(
            request.method,
            api_path(url.path()),
            url.query_pairs().into_owned().collect(),
            request.body.as_deref().map(str::as_bytes),
            lowercase_headers(
                request
                    .headers
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str())),
            ),
        );
        Ok(self.0.dispatch(mock_request))
    }
}

#[cfg(feature = "async")]
impl crate::Transport for MockTransport {
    fn send(&self, request: HttpRequest) -> crate::BoxFuture<'_, Result<HttpResponse>> {
        let response = self.answer(request);
        Box::pin(std::future::ready(response))
    }
}

#[cfg(feature = "blocking")]
impl crate::BlockingTransport for MockTransport {
    fn send(&self, request: HttpRequest) -> Result<HttpResponse> {
        self.answer(request)
    }
}

/// The fake OnlineProxy API. See the [module docs](self).
///
/// Every helper takes `&self`; the state is shared with the clients and transports made from it.
pub struct MockOnlineProxy {
    shared: Shared,
    #[cfg(feature = "mock")]
    server: Option<server::Server>,
}

impl fmt::Debug for MockOnlineProxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MockOnlineProxy")
            .field("base_url", &self.base_url())
            .finish_non_exhaustive()
    }
}

impl Default for MockOnlineProxy {
    fn default() -> Self {
        Self::new(MockOptions::default())
    }
}

impl MockOnlineProxy {
    /// An in-process mock (no server, no sockets) with these options.
    ///
    /// # Panics
    ///
    /// When `options.balance` is not a decimal string with at most 2 fraction digits.
    pub fn new(options: MockOptions) -> Self {
        Self {
            shared: Shared(Arc::new(Mutex::new(MockState::new(options)))),
            #[cfg(feature = "mock")]
            server: None,
        }
    }

    /// Start a local HTTP server on a free port answering from a mock with the default options
    /// (feature `mock`). Dropping the mock stops the server.
    #[cfg(feature = "mock")]
    #[cfg_attr(docsrs, doc(cfg(feature = "mock")))]
    pub async fn start() -> Self {
        Self::start_with(MockOptions::default()).await
    }

    /// [`start`](Self::start) with these options (feature `mock`).
    ///
    /// # Panics
    ///
    /// As [`new`](Self::new).
    #[cfg(feature = "mock")]
    #[cfg_attr(docsrs, doc(cfg(feature = "mock")))]
    pub async fn start_with(options: MockOptions) -> Self {
        let mut mock = Self::new(options);
        mock.server = Some(server::Server::start(mock.shared.clone()).await);
        mock
    }

    /// API root of the mock: the server's `http://127.0.0.1:<port>/api/` after [`start`](Self::start),
    /// else [`MOCK_BASE_URL`] (never contacted).
    pub fn base_url(&self) -> String {
        #[cfg(feature = "mock")]
        if let Some(server) = &self.server {
            return server.base_url();
        }
        MOCK_BASE_URL.to_string()
    }

    /// The in-process transport, for clients you build yourself:
    /// `Client::builder().api_key("mock-key").build_with(mock.transport())`.
    pub fn transport(&self) -> MockTransport {
        MockTransport(self.shared.clone())
    }

    /// A [`ClientBuilder`](crate::ClientBuilder) with the mock's token and [`base_url`](Self::base_url).
    pub fn builder(&self) -> crate::ClientBuilder {
        let key = self.shared.with(|s| s.options.api_key.clone());
        crate::ClientBuilder::new()
            .api_key(key)
            .base_url(self.base_url())
    }

    /// An async client wired to the mock with its token: in-process, or over HTTP after
    /// [`start`](Self::start). To test a wrong token, build one yourself with
    /// `mock.builder().api_key("wrong").build_with(mock.transport())`.
    #[cfg(feature = "async")]
    pub fn client(&self) -> Result<crate::Client> {
        #[cfg(feature = "mock")]
        if self.server.is_some() {
            return self.builder().build();
        }
        self.builder().build_with(self.transport())
    }

    /// A blocking client wired to the mock with its token (feature `blocking`): in-process, or over HTTP
    /// after [`start`](Self::start) (then create it outside the async runtime, e.g. in `spawn_blocking`).
    #[cfg(feature = "blocking")]
    #[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
    pub fn client_blocking(&self) -> Result<crate::blocking::Client> {
        #[cfg(feature = "mock")]
        if self.server.is_some() {
            return self.builder().build_blocking();
        }
        self.builder().build_blocking_with(self.transport())
    }

    /// Set the balance, USD (`"5.00"`).
    ///
    /// # Panics
    ///
    /// When `amount` is not a decimal string with at most 2 fraction digits.
    pub fn set_balance(&self, amount: &str) {
        let cents = to_cents(amount).unwrap_or_else(|| {
            panic!("MockOnlineProxy: amount must be a decimal string, got {amount:?}")
        });
        self.shared.with(|s| s.balance = cents);
    }

    /// The balance, USD, as `client().balance()` reports it.
    pub fn balance(&self) -> String {
        self.shared.with(|s| from_cents(s.balance))
    }

    /// Put an offer on sale.
    pub fn add_offer(&self, offer: MockOffer) {
        self.shared.with(|s| s.offers.push(offer));
    }

    /// Set the stock of the offer of `country` and `type`.
    ///
    /// # Panics
    ///
    /// When there is no such offer.
    pub fn set_stock(&self, country: &str, r#type: ProxyType, n: u32) {
        let found = self.shared.with(|s| {
            s.offers
                .iter_mut()
                .find(|o| o.country == country && o.r#type == r#type)
                .map(|o| o.stock = n)
                .is_some()
        });
        assert!(found, "MockOnlineProxy: no offer {country}/{type}");
    }

    /// Move the clock forward: cooldowns run down and orders expire.
    pub fn advance_clock(&self, seconds: u64) {
        let seconds = i64::try_from(seconds).unwrap_or(i64::MAX);
        self.shared.with(|s| s.now = s.now.saturating_add(seconds));
    }

    /// The order ends now: it moves to `proxies(Some(true))` and its operations answer 400.
    ///
    /// # Panics
    ///
    /// When there is no order `order_id`.
    pub fn expire(&self, order_id: u64) {
        let found = self.shared.with(|s| {
            let now = s.now;
            s.orders
                .get_mut(&order_id)
                .map(|o| o.stop_at = now)
                .is_some()
        });
        assert!(found, "MockOnlineProxy: no order {order_id}");
    }

    /// The next request answers `status` with `body`. `None`: the default body of the status
    /// (`{"message": …}`, `{message, errors: {}}` for 422); 429 adds `Retry-After: 60`.
    /// `fail_next(200, Some(json!({"error": "WARNING_LOW_BALANCE"})))` reproduces the billing quirk.
    /// Failures queue up; each is used once.
    pub fn fail_next(&self, status: u16, body: Option<Value>) {
        self.push_failure(None, status, body, false);
    }

    /// [`fail_next`](Self::fail_next) for the next request to `path` only (relative to `/api/`, e.g.
    /// `v1/sale/order`).
    pub fn fail_next_on(&self, path: impl Into<String>, status: u16, body: Option<Value>) {
        self.push_failure(Some(path.into()), status, body, false);
    }

    /// The next request fails at transport level: a non-JSON body with HTTP `status` (502 in the other
    /// SDKs' default), which the client reports as [`Error::Transport`].
    pub fn fail_next_transport(&self, status: u16) {
        self.push_failure(None, status, None, true);
    }

    /// [`fail_next_transport`](Self::fail_next_transport) for the next request to `path` only.
    pub fn fail_next_transport_on(&self, path: impl Into<String>, status: u16) {
        self.push_failure(Some(path.into()), status, None, true);
    }

    fn push_failure(
        &self,
        path: Option<String>,
        status: u16,
        body: Option<Value>,
        transport: bool,
    ) {
        self.shared.with(|s| {
            s.failures.push(Failure {
                path,
                status,
                body,
                transport,
            });
        });
    }

    /// Bought orders, oldest first (copies).
    pub fn orders(&self) -> Vec<MockOrder> {
        self.shared.with(|s| s.orders.values().cloned().collect())
    }

    /// Every request received, in order (copies).
    pub fn requests(&self) -> Vec<MockRequest> {
        self.shared.with(|s| s.requests.clone())
    }

    /// Back to the constructor's state: balance, offers, clock; no orders, logs or failures. A started
    /// server keeps running.
    pub fn reset(&self) {
        self.shared.with(MockState::reset);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_paths() {
        assert_eq!(api_path("/api/client/v1/balance"), "client/v1/balance");
        assert_eq!(api_path("/x/api/v1/sale/pools"), "v1/sale/pools");
        assert_eq!(api_path("/nope"), "nope");
    }
}
