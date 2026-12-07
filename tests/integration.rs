//! Opt-in integration test against a LOCAL backend, read-only calls only. Skipped unless both are set:
//!
//! ```text
//! ONLINEPROXY_IT_BASE=http://onlinesim-mobile-proxy-reseller.test/api/ ONLINEPROXY_IT_KEY=<token> \
//!     cargo test --test integration
//! ```
//!
//! A non-local host is refused.

use onlineproxy_rs_api::types::{OrdersListParams, ProxyFilter};
use onlineproxy_rs_api::{ApiErrorKind, Client};

/// The local client, or `None` (test skipped) without the environment.
fn local() -> Option<(String, Client)> {
    let base = std::env::var("ONLINEPROXY_IT_BASE").ok()?;
    let key = std::env::var("ONLINEPROXY_IT_KEY").ok()?;
    let host = reqwest::Url::parse(&base)
        .expect("ONLINEPROXY_IT_BASE is a URL")
        .host_str()
        .unwrap_or_default()
        .to_string();
    assert!(
        host == "localhost"
            || host == "127.0.0.1"
            || host.ends_with(".test")
            || host.ends_with(".localhost"),
        "refusing non-local integration host {host}"
    );
    // Test-only: local backends use a self-signed certificate. Not part of the SDK API.
    let http = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap();
    let client = Client::builder()
        .api_key(key)
        .base_url(&base)
        .build_with(http)
        .unwrap();
    Some((base, client))
}

fn is_money(s: &str) -> bool {
    let digits = s.strip_prefix('-').unwrap_or(s);
    matches!(digits.split_once('.'), Some((w, f)) if !w.is_empty() && f.len() == 2
        && w.bytes().chain(f.bytes()).all(|b| b.is_ascii_digit()))
}

#[tokio::test]
async fn read_only_calls() {
    let Some((base, client)) = local() else {
        eprintln!("skipped: set ONLINEPROXY_IT_BASE and ONLINEPROXY_IT_KEY");
        return;
    };
    let any = ProxyFilter::default();
    assert!(is_money(&client.client().balance().await.unwrap().balance));
    client.client().filters(&any).await.unwrap();
    for tariff in client.client().tariffs(&any).await.unwrap() {
        assert!(is_money(&tariff.price), "{tariff:?}");
    }
    client.client().proxies(None).await.unwrap();
    let page = client
        .orders()
        .list(&OrdersListParams::default())
        .await
        .unwrap();
    assert_eq!(page.meta.per_page, 15);
    client.account().payment().await.unwrap();
    client.account().periods().await.unwrap();
    client.account().fee().await.unwrap();

    let http = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .build()
        .unwrap();
    let anon = Client::builder()
        .base_url(&base)
        .build_with(http.clone())
        .unwrap();
    anon.sale().catalog().await.unwrap();
    anon.sale().countries().await.unwrap();

    let bad = Client::builder()
        .api_key("0|wrong")
        .base_url(&base)
        .build_with(http)
        .unwrap();
    let error = bad.client().balance().await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Auth));
}
