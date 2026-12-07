# Testing

> Test your integration offline with MockOnlineProxy — no network, token or money.

`MockOnlineProxy` is an in-process fake of the OnlineProxy API that ships with the crate. It is a `Transport` and a `BlockingTransport` that answer like the real backend — same shapes, same statuses and messages, `Retry-After` on cooldowns — and keep a balance, offers, orders and their rotation times. Your code talks to a normal `Client` (or `blocking::Client`), so nothing in it changes for tests. It is deterministic: ids, logins, ports and rotation tokens come from a counter, and time stands still until you call `advance_clock`.

## Setup

Enable the `mock-transport` feature for your tests. It adds no dependencies and works with the async client (default) and with `blocking`:

```toml
[dev-dependencies]
onlineproxy-rs-api = { version = "0.1", features = ["mock-transport"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust
use onlineproxy_rs_api::mock::{MockOnlineProxy, MockOptions};

fn setup() -> onlineproxy_rs_api::Result<()> {
    let mock = MockOnlineProxy::new(MockOptions { balance: "10.00".into(), ..MockOptions::default() });
    let client = mock.client()?; // a Client wired to the mock; `client_blocking()` for the blocking one
    Ok(())
}
```

```rust
pub struct MockOptions {
    pub api_key: String,         // default "mock-key"
    pub balance: String,         // USD, default "100.00"
    pub offers: Vec<MockOffer>,  // replaces the defaults
    pub clock: i64,              // Unix seconds, default 1767225600 (2026-01-01T00:00:00Z)
}
```

<table>
<thead>
  <tr>
    <th>
      Field
    </th>
    
    <th>
      Default
    </th>
    
    <th>
      Description
    </th>
  </tr>
</thead>

<tbody>
  <tr>
    <td>
      <code>
        api_key
      </code>
    </td>
    
    <td>
      <code>
        "mock-key"
      </code>
    </td>
    
    <td>
      Token the mock accepts. <code>
        mock.client()
      </code>
      
       uses it.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        balance
      </code>
    </td>
    
    <td>
      <code>
        "100.00"
      </code>
    </td>
    
    <td>
      Starting balance, USD, a decimal string.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        offers
      </code>
    </td>
    
    <td>
      DE private and US shared, see below
    </td>
    
    <td>
      What is on sale.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        clock
      </code>
    </td>
    
    <td>
      <code>
        2026-01-01T00:00:00Z
      </code>
    </td>
    
    <td>
      Start of the mock clock; it moves only with <code>
        advance_clock
      </code>
      
      .
    </td>
  </tr>
</tbody>
</table>

`MockOffer`: `{ country, type, operator, city, region: Option<String>, protocol: Vec<Protocol>, prices: BTreeMap<u32, String>, stock, city_rotation: Option<bool> }` (`city_rotation` `None`: on for private offers). Defaults (`mock::default_offers()`):

<table>
<thead>
  <tr>
    <th>
      country
    </th>
    
    <th>
      type
    </th>
    
    <th>
      operator / city
    </th>
    
    <th>
      prices (1 / 7 / 30 days)
    </th>
    
    <th>
      stock
    </th>
    
    <th>
      city rotation
    </th>
  </tr>
</thead>

<tbody>
  <tr>
    <td>
      <code>
        DE
      </code>
    </td>
    
    <td>
      <code>
        private
      </code>
    </td>
    
    <td>
      Vodafone / Berlin
    </td>
    
    <td>
      <code>
        2.50
      </code>
      
       / <code>
        12.00
      </code>
      
       / <code>
        40.00
      </code>
    </td>
    
    <td>
      5
    </td>
    
    <td>
      yes
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        US
      </code>
    </td>
    
    <td>
      <code>
        shared
      </code>
    </td>
    
    <td>
      Verizon / New York
    </td>
    
    <td>
      <code>
        0.90
      </code>
      
       / <code>
        5.00
      </code>
      
       / <code>
        18.00
      </code>
    </td>
    
    <td>
      5
    </td>
    
    <td>
      no
    </td>
  </tr>
</tbody>
</table>

To build the client yourself (other options, a wrong token), pass `mock.transport()`; any base URL works. `mock.builder()` returns a `ClientBuilder` with the mock's token and base URL already set.

```rust
use onlineproxy_rs_api::Client;
use onlineproxy_rs_api::mock::MockOnlineProxy;

fn wrong_token() -> onlineproxy_rs_api::Result<()> {
    let mock = MockOnlineProxy::default();
    let client = Client::builder().api_key("wrong").build_with(mock.transport())?; // every call: 401
    Ok(())
}
```

## A full example

Buy a proxy, rotate its IP, hit the 120-second cooldown, move the clock, rotate again. No sleeping: the cooldown follows the mock clock.

```rust
use onlineproxy_rs_api::ApiErrorKind;
use onlineproxy_rs_api::mock::{MockOnlineProxy, MockOptions};
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};

#[tokio::test]
async fn rotates_waits_out_the_cooldown_rotates_again() {
    let mock = MockOnlineProxy::new(MockOptions { balance: "10.00".into(), ..MockOptions::default() });
    let client = mock.client().unwrap();

    let filters = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
    let tariff = client.client().tariffs(&filters).await.unwrap().remove(0);
    let params = OrderProxyParams { filters, period: tariff.period, price: tariff.price };
    let proxy = client.client().order(&params).await.unwrap();
    assert_eq!(mock.balance(), "7.50");

    let url = proxy.rotate_ip_url.unwrap();
    client.client().rotate(&url).await.unwrap();
    let error = client.client().rotate(&url).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::RateLimit));
    assert_eq!(error.api().unwrap().retry_after, Some(120));

    mock.advance_clock(120);
    client.client().rotate(&url).await.unwrap();
}
```

The blocking client works the same way without any runtime: `mock.client_blocking()`, then the same calls without `.await`.

## Errors

`fail_next(status, body)` makes the next request answer that status. With `None` it sends the server's default: `{"message": "Unauthenticated."}` for 401, `Too Many Attempts.` plus `Retry-After: 60` for 429, `Banned` for 456, `{message, errors: {}}` for 422. `fail_next(200, Some(json!({"error": "WARNING_LOW_BALANCE"})))` reproduces the billing answer the server sends with HTTP 200. `fail_next_on(path, status, body)` fails only the next request to `path` (relative to `/api/`). `fail_next_transport(status)` / `fail_next_transport_on(path, status)` make the next request fail with a non-JSON body (`Error::Transport`). Failures queue up; each is used once.

```rust
use onlineproxy_rs_api::{ApiErrorKind, Error};
use onlineproxy_rs_api::mock::MockOnlineProxy;
use onlineproxy_rs_api::types::SaleOrderParams;
use serde_json::json;

#[tokio::test]
async fn maps_server_failures_to_errors() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();

    mock.fail_next(456, None);
    assert_eq!(client.client().balance().await.unwrap_err().kind(), Some(ApiErrorKind::Banned));

    mock.fail_next_on("v1/sale/order", 200, Some(json!({ "error": "WARNING_LOW_BALANCE" })));
    let params = SaleOrderParams { period: 1, price: "2.50".into(), ..SaleOrderParams::default() };
    let error = client.sale().order_many(&params).await.unwrap_err();
    assert_eq!((error.status(), error.api().unwrap().message.as_str()), (Some(200), "WARNING_LOW_BALANCE"));

    mock.fail_next_transport(503);
    let error = client.client().balance().await.unwrap_err();
    assert!(matches!(error, Error::Transport { status: Some(503), .. }));

    assert_eq!(client.client().balance().await.unwrap().balance, "100.00"); // one-shot
}
```

The state produces the real errors too: 401 `Unauthenticated.` without a valid token, 404 `Order not found.` for an unknown id, 422 with `errors` for invalid parameters, 400 `No proxies available to order` for a wrong price or no stock, `Low Balance` / `Insufficient funds.` when the balance is short, `Order is not on sale` / `Proxy expired.` for an expired order, 429 with `Retry-After` on the rotation cooldowns (token 120 s, order 60 s, city 180 s).

## Inspecting requests

`mock.requests()` lists every request received: `MockRequest { method, path, query, body, headers }`, `path` relative to `/api/`, `query` the `(key, value)` pairs in order (repeated keys such as `geo_country[]` repeat; `query_one` / `query_all` read them), `body` the parsed JSON, header names lowercase (`header(name)`).

```rust
use onlineproxy_rs_api::Method;
use onlineproxy_rs_api::mock::MockOnlineProxy;
use onlineproxy_rs_api::types::ProxyFilter;

#[tokio::test]
async fn sends_filters_with_brackets() {
    let mock = MockOnlineProxy::default();
    let filter = ProxyFilter { geo_country: vec!["DE".into(), "US".into()], ..ProxyFilter::default() };
    mock.client().unwrap().client().tariffs(&filter).await.unwrap();

    let request = &mock.requests()[0];
    assert_eq!((request.method, request.path.as_str()), (Method::Get, "client/v1/tariffs"));
    assert_eq!(request.query_all("geo_country[]"), vec!["DE", "US"]);
    assert_eq!(request.header("authorization"), Some("Bearer mock-key"));
}
```

## Control API

<table>
<thead>
  <tr>
    <th>
      Member
    </th>
    
    <th>
      Description
    </th>
  </tr>
</thead>

<tbody>
  <tr>
    <td>
      <code>
        MockOnlineProxy::new(options)
      </code>
      
       / <code>
        default()
      </code>
    </td>
    
    <td>
      An in-process mock.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        client()
      </code>
      
       / <code>
        client_blocking()
      </code>
    </td>
    
    <td>
      A normal <code>
        Client
      </code>
      
       / <code>
        blocking::Client
      </code>
      
       wired to the mock.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        transport()
      </code>
    </td>
    
    <td>
      The <code>
        MockTransport
      </code>
      
       (<code>
        Transport
      </code>
      
       + <code>
        BlockingTransport
      </code>
      
      , cheap to clone).
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        builder()
      </code>
      
       / <code>
        base_url()
      </code>
    </td>
    
    <td>
      A <code>
        ClientBuilder
      </code>
      
       with the mock's token and base URL / that base URL.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        set_balance(amount)
      </code>
      
       / <code>
        balance()
      </code>
    </td>
    
    <td>
      Set / read the balance, a decimal string. <code>
        set_balance
      </code>
      
       panics on anything else.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        add_offer(offer)
      </code>
    </td>
    
    <td>
      Put an offer on sale.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        set_stock(country, type, n)
      </code>
    </td>
    
    <td>
      Set the stock of an offer; panics for an unknown one.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        advance_clock(seconds)
      </code>
    </td>
    
    <td>
      Move time forward: cooldowns run down, orders expire.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        expire(order_id)
      </code>
    </td>
    
    <td>
      The order ends now; panics for an unknown one.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        fail_next(status, body)
      </code>
      
       / <code>
        fail_next_on(path, status, body)
      </code>
    </td>
    
    <td>
      The next request (to <code>
        path
      </code>
      
       only) answers that status and body.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        fail_next_transport(status)
      </code>
      
       / <code>
        fail_next_transport_on(path, status)
      </code>
    </td>
    
    <td>
      The next request fails with a non-JSON body.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        orders()
      </code>
    </td>
    
    <td>
      Copies of the bought orders (<code>
        MockOrder
      </code>
      
      ), for assertions.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        requests()
      </code>
    </td>
    
    <td>
      Copies of the requests received.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        reset()
      </code>
    </td>
    
    <td>
      Back to the constructor's state (balance, offers, clock).
    </td>
  </tr>
</tbody>
</table>

## Over HTTP (feature `mock`)

With the `mock` feature, `MockOnlineProxy::start().await` (or `start_with(options)`) also serves the same state on a local port (wiremock, needs a tokio runtime), for code that builds its own HTTP client from a base URL. `base_url()` is then `http://127.0.0.1:<port>/api/`, and `client()` / `client_blocking()` go through real HTTP. All helpers above work the same.

## What the mock does

- **Client API**: `filters` lists the values of offers in stock (`geo_country` arrives as an object with numeric keys when there are more than two countries, as on the server — the client normalizes it); `tariffs` gives the minimum price per period; `order` takes the exact minimum price, charges the balance and lowers the stock; `proxies` splits active and expired by the clock; `update_proxy` validates the frequencies; fingerprints work on private proxies only.
- **Sale**: `catalog`, `countries`, `pools` and `offer` are derived from the offers; `order_many` buys at an exact pool price; `batch_order` buys all `count` at once or answers 400; showcase purchases (`proxy_id`) are not modelled (422 `The proxy_id is invalid.`); subscriptions and deferred orders are stored (deferred ones stay `new`: nothing links them to a top-up).
- **Orders**: paginated 15 per page with `links`/`meta`; `external_ip` is `192.0.2.<id mod 256>`; `vpn_config` is a `text/plain` `config.ovpn`; `change_protocol` switches protocol and port (at most twice); `recover` succeeds at once; `feedback` answers 201, then 200.
- **Account**: `payment` amounts are numbers, bonus `None`; `check_balance` uses the money balance only; `periods` `[1, 7, 14, 30]`; `fee` 30 % / `0.30`.
- Not imitated: the global rate limits (60/120 per minute), bonuses, reboot intervals of recoveries, another account's resources (403).
