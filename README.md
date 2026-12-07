[![Crates.io](https://img.shields.io/crates/v/onlineproxy-rs-api.svg)](https://crates.io/crates/onlineproxy-rs-api)
[![docs.rs](https://img.shields.io/docsrs/onlineproxy-rs-api)](https://docs.rs/onlineproxy-rs-api)
[![CI](https://github.com/on-org/onlineproxy-rs-api/actions/workflows/ci.yml/badge.svg)](https://github.com/on-org/onlineproxy-rs-api/actions/workflows/ci.yml)

# onlineproxy-rs-api

Typed Rust client for the [OnlineProxy](https://onlineproxy.io) API: buy mobile proxies, manage and rotate them.
Async (`reqwest`) and blocking clients with the same methods; Rust 1.85+.

```toml
[dependencies]
onlineproxy-rs-api = "0.1"   # features = ["blocking"] for the blocking client
```

```rust
use onlineproxy_rs_api::Client;
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};

#[tokio::main]
async fn main() -> onlineproxy_rs_api::Result<()> {
    let client = Client::new(std::env::var("ONLINEPROXY_KEY").unwrap_or_default())?;
    println!("balance: {} USD", client.client().balance().await?.balance);

    let filters = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
    let Some(tariff) = client.client().tariffs(&filters).await?.into_iter().next() else {
        return Ok(());
    };
    let proxy = client
        .client()
        .order(&OrderProxyParams { filters, period: tariff.period, price: tariff.price })
        .await?;
    println!("{}:{}", proxy.host, proxy.port);
    if let Some(url) = &proxy.rotate_ip_url {
        client.client().rotate(url).await?;
    }
    Ok(())
}
```

## Testing

`MockOnlineProxy` (feature `mock-transport`, no extra dependencies) is a built-in offline fake of the API: test
your integration without network, token or money. More in the [testing guide](https://on-org.github.io/onlineproxy-rs-api/testing).

```rust
use onlineproxy_rs_api::mock::{MockOnlineProxy, MockOptions};
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};

#[tokio::main]
async fn main() -> onlineproxy_rs_api::Result<()> {
    let mock = MockOnlineProxy::new(MockOptions { balance: "10.00".into(), ..MockOptions::default() });
    let client = mock.client()?;

    let filters = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
    let tariff = client.client().tariffs(&filters).await?.remove(0);
    let params = OrderProxyParams { filters, period: tariff.period, price: tariff.price };
    let proxy = client.client().order(&params).await?;
    assert_eq!(mock.balance(), "7.50");

    let url = proxy.rotate_ip_url.unwrap();
    client.client().rotate(&url).await?;
    let error = client.client().rotate(&url).await.unwrap_err(); // 120 s cooldown
    assert_eq!(error.api().unwrap().retry_after, Some(120));
    mock.advance_clock(120);
    client.client().rotate(&url).await?;
    Ok(())
}
```

Documentation: **https://on-org.github.io/onlineproxy-rs-api/** · API reference: [docs.rs](https://docs.rs/onlineproxy-rs-api) · Changes: [CHANGELOG.md](CHANGELOG.md) · License: Apache-2.0
