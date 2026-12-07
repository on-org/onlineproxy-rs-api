---
title: onlineproxy-rs-api
description: Typed async and blocking Rust client for the OnlineProxy API — buy mobile proxies, manage and rotate them.
---

## Install

Rust 1.85 or newer. The async client runs on `reqwest` (any tokio runtime); the blocking one is behind a feature.

```toml
[dependencies]
onlineproxy-rs-api = "0.1"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

| Feature | Default | What |
|---|---|---|
| `async` | yes | `Client`: `async` methods. |
| `blocking` | no | `blocking::Client`: the same methods without `.await`. |
| `mock-transport` | no | `mock::MockOnlineProxy`: an in-process fake OnlineProxy API for your own tests, no extra dependencies ([Testing](/testing)). |
| `mock` | no | `mock-transport` plus `MockOnlineProxy::start()`, the same fake over local HTTP (wiremock). |

## Quick start

Check the balance, pick a tariff, buy a proxy, rotate its IP.

```rust
use onlineproxy_rs_api::Client;
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter, ProxyType};

#[tokio::main]
async fn main() -> onlineproxy_rs_api::Result<()> {
    let client = Client::new(std::env::var("ONLINEPROXY_KEY").unwrap_or_default())?;

    let balance = client.client().balance().await?;
    println!("balance: {} USD", balance.balance);

    let filters = ProxyFilter {
        geo_country: vec!["DE".into()],
        r#type: vec![ProxyType::Private],
        ..ProxyFilter::default()
    };
    let Some(tariff) = client.client().tariffs(&filters).await?.into_iter().next() else {
        println!("nothing on sale");
        return Ok(());
    };

    // The price must be the current tariff price; the balance is charged.
    let params = OrderProxyParams { filters, period: tariff.period, price: tariff.price };
    let proxy = client.client().order(&params).await?;
    println!("{}://{}:{}", proxy.protocol, proxy.host, proxy.port);

    if let Some(url) = &proxy.rotate_ip_url {
        client.client().rotate(url).await?;
    }
    Ok(())
}
```

Blocking: `onlineproxy_rs_api::blocking::Client::new(token)?` and the same calls without `.await` (feature `blocking`).

## Client options

```rust
use std::time::Duration;

let client = Client::builder()
    .api_key("your-token")
    .lang("en")
    .timeout(Duration::from_secs(15))
    .build()?;
```

| Builder method | Type | Default | Description |
|---|---|---|---|
| `api_key` | `impl Into<String>` | — | API token (`<id>\|<secret>`), sent as `Authorization: Bearer <token>`, never in the URL. Not needed for `client().rotate`, `sale().catalog`, `sale().countries`. |
| `base_url` | `impl Into<String>` | `https://onlineproxy.io/api/` | API root; the client appends `client/v1/…` or `v1/…`. Trailing slash optional. |
| `lang` | `impl Into<String>` | — | Language of server messages (`lang` query parameter), e.g. `en`, `ru`. Unset: the account language. |
| `timeout` | `Duration` | 30 s | Per-request timeout, also applied to an injected `reqwest` client. |

Finish with `build()` (async, default `reqwest::Client`), `build_with(transport)` (your `reqwest::Client` — proxy, TLS — or any `Transport`, e.g. a fake in tests), `build_blocking()` or `build_blocking_with(transport)`. Clients are cheap to clone. Every request sends `Accept: application/json` and `User-Agent: onlineproxy-rs-api/<version>`.

Sections: [`client.client()`](/client) (Client API: buy one proxy, manage, rotate), [`client.sale()`](/sale) (catalog, pools, batch and deferred purchases), [`client.orders()`](/orders) (bought orders), [`client.account()`](/account) (balances, config). Offline testing: [MockOnlineProxy](/testing).

Returned structs keep the server's snake_case field names. Money is a decimal `String` (`"2.50"`) — never a float — except `account().payment()` amounts and `account().fee().percent`, which the server sends as numbers (`f64`); dates are ISO-8601 strings. The `{ "data": … }` wrapper of the `v1` API is removed, except for the paginated `orders().list()`. The lists of `client().filters()` are always `Vec`s (the server may send objects with numeric keys).

Inputs are `ProxyFilter { geo_country, geo_region, geo_city, geo_operator, type, protocol, city_rotation }` (lists; empty = any; `city_rotation` only for purchases) and one params struct per method, all with `Default`.

## Error handling

Every call returns `onlineproxy_rs_api::Result<T>`; the error is the enum `Error`. Branch on `kind()` or `status()`, never on `message`: it is localized.

| Variant | When | Data |
|---|---|---|
| `Error::Api(ApiError)` | Any error answer, and HTTP 200 `{"error": "…"}` (billing errors of `sale().order_many`, `sale().batch_order`, `account().check_balance`). | `kind`, `status`, `message`, `errors`, `body`, `retry_after` |
| `Error::Transport` | Network error, request timeout, or a body that is not JSON. | `message`, `status` (`None` without a response), `body` (first 500 chars) |
| `Error::Decode` | The JSON does not have the expected shape. | message |
| `Error::Config` | The client could not be built (bad base URL). | message |

`ApiErrorKind` by HTTP status: `Auth` (401, 403), `Banned` (456), `NotFound` (404), `Validation` (422; `errors` maps a field path such as `filters.type` to messages), `RateLimit` (429; `retry_after` in seconds, `None` without `Retry-After`), `Other` (400 business refusals, 500, the 200 billing answers).

```rust
use onlineproxy_rs_api::{ApiErrorKind, Error};

match client.orders().rotate(id).await {
    Ok(rotation) => println!("next rotation in {} s", rotation.rotate_ip_available_in),
    Err(Error::Api(e)) if e.kind == ApiErrorKind::RateLimit => {
        println!("retry in {} s", e.retry_after.unwrap_or(60))
    }
    Err(Error::Api(e)) if e.is_validation() => println!("{:?}", e.errors),
    Err(e) => return Err(e),
}
```
