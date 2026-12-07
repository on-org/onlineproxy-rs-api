//! Typed Rust client for the [OnlineProxy](https://onlineproxy.io) API: buy mobile proxies, manage and
//! rotate them. Docs: <https://on-org.github.io/onlineproxy-rs-api/>.
//!
//! # Features
//!
//! - `async` (default): [`Client`] on `reqwest`.
//! - `blocking`: [`blocking::Client`], the same methods without `.await`.
//! - `mock-transport`: [`mock::MockOnlineProxy`], an in-process fake OnlineProxy API for your own tests
//!   (no extra dependencies; use it with `async` or `blocking`).
//! - `mock`: `mock-transport` plus [`mock::MockOnlineProxy::start`], the same fake over local HTTP
//!   (wiremock).
//!
//! # Example
//!
//! ```no_run
//! # #[cfg(feature = "async")]
//! # async fn demo() -> onlineproxy_rs_api::Result<()> {
//! use onlineproxy_rs_api::Client;
//! use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};
//!
//! let client = Client::new("your-token")?;
//! let balance = client.client().balance().await?;
//!
//! let filters = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
//! if let Some(tariff) = client.client().tariffs(&filters).await?.first() {
//!     let params = OrderProxyParams { filters, period: tariff.period, price: tariff.price.clone() };
//!     let proxy = client.client().order(&params).await?;
//!     println!("balance {} USD, proxy {}:{}", balance.balance, proxy.host, proxy.port);
//!     if let Some(url) = &proxy.rotate_ip_url {
//!         client.client().rotate(url).await?;
//!     }
//! }
//! # Ok(())
//! # }
//! ```

#![cfg_attr(docsrs, feature(doc_cfg))]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod de;
mod error;

/// Modules that need a client (feature `async` or `blocking`).
macro_rules! with_client {
    ($($item:item)*) => { $( #[cfg(any(feature = "async", feature = "blocking"))] $item )* };
}

with_client! {
    #[macro_use]
    mod section;

    mod account;
    mod client;
    mod client_api;
    mod orders;
    mod sale;
    mod transport;
    mod wire;

    pub use account::Account;
    pub use client::ClientBuilder;
    pub use client_api::ClientApi;
    pub use orders::Orders;
    pub use sale::Sale;
    pub use transport::{BlockingTransport, BoxFuture, HttpRequest, HttpResponse, Method, Transport};
    pub use wire::{DEFAULT_BASE_URL, DEFAULT_TIMEOUT, USER_AGENT};
}

#[cfg(feature = "blocking")]
#[cfg_attr(docsrs, doc(cfg(feature = "blocking")))]
pub mod blocking;

#[cfg(all(
    feature = "mock-transport",
    any(feature = "async", feature = "blocking")
))]
#[cfg_attr(docsrs, doc(cfg(feature = "mock-transport")))]
pub mod mock;

pub mod types;

#[cfg(feature = "async")]
pub use client::Client;
pub use error::{ApiError, ApiErrorKind, Error, Result};
