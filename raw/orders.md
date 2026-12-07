# Orders

> Bought orders — list, settings, rotation, credentials, VPN config, protocol change, recovery, feedback — client.orders().

An order is a bought proxy; its `id` is the proxy `id` of the [Client API](/client).

`Order`: `{ id, proxy_id, user_id, login, password, protocol, host, port, ip_version, private, geo_country, geo_region, geo_city, geo_operator, rotate_ip_token, rotate_ip_freq, ip_rotated_at, city_rotation, rotate_city_freq, city_rotated_at, credentials_changed_at, credentials_change_seen_at, fingerprint, price, fee, income, bonus, prolong_period, prolong_status, prolong_order_id, period, batch_order_id, stop_at, created_at, updated_at }`. Money fields are decimal strings.

All methods can fail with `ApiErrorKind::Auth` (401, or 403 for another account's order), `NotFound`, `Banned`, `RateLimit` and `Error::Transport`.

## list

Your orders, newest first, 15 per page.

```rust
pub async fn list(&self, params: &OrdersListParams) -> Result<Page<BuyerOrder>>
```

<table>
<thead>
  <tr>
    <th>
      Field
    </th>
    
    <th>
      Type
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
        from
      </code>
      
      , <code>
        to
      </code>
    </td>
    
    <td>
      <code>
        Option<String>
      </code>
    </td>
    
    <td>
      Creation time bounds, inclusive. Prefer ISO-8601 with an offset: a value without one is read as UTC+3.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        page
      </code>
    </td>
    
    <td>
      <code>
        Option<u32>
      </code>
    </td>
    
    <td>
      From 1.
    </td>
  </tr>
</tbody>
</table>

`Page<T>`: `{ data: Vec<T>, links: { first, last, prev, next }, meta: { current_page, from, last_page, links, path, per_page, to, total } }`. `BuyerOrder` is `{ order: Order (flattened), proxy, cashback, debit_bonus_transaction, credit_bonus_transaction }`.

```rust
let page = client.orders().list(&OrdersListParams { page: Some(1), ..OrdersListParams::default() }).await?;
println!("{} orders", page.meta.total);
```

## update

Changes rotation intervals and auto-renewal; `None` fields keep their values.

```rust
pub async fn update(&self, id: u64, params: &UpdateOrderParams) -> Result<Order>
```

<table>
<thead>
  <tr>
    <th>
      Field
    </th>
    
    <th>
      Type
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
        rotate_ip_freq
      </code>
    </td>
    
    <td>
      <code>
        Option<u32>
      </code>
    </td>
    
    <td>
      Minutes, 0–60; <code>
        0
      </code>
      
       — off.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        rotate_city_freq
      </code>
    </td>
    
    <td>
      <code>
        Option<u32>
      </code>
    </td>
    
    <td>
      Hours: 0, 2, 8, 12 or 24; <code>
        0
      </code>
      
       — off.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        prolong_period
      </code>
    </td>
    
    <td>
      <code>
        Option<Option<u32>>
      </code>
    </td>
    
    <td>
      Auto-renewal period, days; <code>
        Some(None)
      </code>
      
       sends <code>
        null
      </code>
      
       and turns it off.
    </td>
  </tr>
</tbody>
</table>

```rust
let params = UpdateOrderParams { prolong_period: Some(Some(30)), ..UpdateOrderParams::default() };
let order = client.orders().update(id, &params).await?;
```

Errors: `Validation` (`The selected renewal period is not available.`, `Renewal is not available.`), `Other` 400 `Proxy expired.`.

## rotate

Queues an IP rotation. Once per 60 s per order.

```rust
pub async fn rotate(&self, id: u64) -> Result<OrderRotation> // { rotate_ip_available_in: u64 }
```

```rust
let rotation = client.orders().rotate(id).await?;
```

Errors: `RateLimit` (cooldown), `Other` 400 (no IP rotation, or not active).

## credentials

Current connection settings of an active order. 10 requests per minute per user.

```rust
pub async fn credentials(&self, id: u64) -> Result<Credentials> // { protocol, host, port, login, password }
```

```rust
let c = client.orders().credentials(id).await?;
println!("{}://{}:{}@{}:{}", c.protocol, c.login, c.password, c.host, c.port);
```

Errors: `Other` 400 `Order is not on sale`.

## external_ip

The IP address seen through the proxy. Can take about 10 s.

```rust
pub async fn external_ip(&self, id: u64) -> Result<ExternalIp> // { ip: String }
```

```rust
let ip = client.orders().external_ip(id).await?.ip;
```

Errors: `Other` 400 (not active, IP not determined).

## vpn_config

Downloads the OpenVPN configuration of an active order whose provider supports it.

```rust
pub async fn vpn_config(&self, id: u64) -> Result<VpnConfig> // { content_type, filename: Option<String>, bytes: Vec<u8> }
```

`content_type` is `text/plain` (a `config.ovpn`) or `application/zip`, depending on the provider; `filename` comes from `Content-Disposition`.

```rust
let file = client.orders().vpn_config(id).await?;
std::fs::write(file.filename.as_deref().unwrap_or("config.ovpn"), &file.bytes).ok();
```

Errors: `Other` 400 (not active, no VPN), `Other` 500 (invalid provider answer).

## change_protocol

Switches the proxy to another protocol, at most twice per order. Credentials or even the proxy may change: apply the `to` values.

```rust
pub async fn change_protocol(&self, id: u64, protocol: Protocol) -> Result<ProtocolChange>
```

`ProtocolChange`: `{ id, order_id, changes: { protocol, login, password, host, port, proxy_id }, created_at, updated_at }`, each change an `Option<Change { from, to }>`.

```rust
let change = client.orders().change_protocol(id, Protocol::Socks5).await?;
if let Some(port) = change.changes.port {
    println!("port {} -> {}", port.from, port.to);
}
```

Errors: `Other` 400 `Protocol change is not available.`, `RateLimit` (a change in progress, `retry_after: None`), `Validation`.

## recover

Queues a recovery of a non-working private proxy: health check, reboot, check again and, with `replace_allowed`, a replacement.

```rust
pub async fn recover(&self, id: u64, replace_allowed: bool) -> Result<ProxyRecovery>
```

`ProxyRecovery`: `{ id, order_id, replace_allowed, state, precheck, reboot, postcheck, replace, replace_changes, status, ticket_id, available_in, created_at, updated_at }`. `status` is `None` while in progress.

```rust
let recovery = client.orders().recover(id, false).await?;
```

Errors: `Other` 400 `Recovery is not supported.` / `Order is not on sale`, `RateLimit` (the previous recovery is not finished, or the reboot interval).

## recovery

A recovery; poll it until `status` is not `None`.

```rust
pub async fn recovery(&self, recovery_id: u64) -> Result<ProxyRecovery>
```

```rust
let status = client.orders().recovery(7).await?.status;
```

Errors: `NotFound` `ProxyRecovery not found.`.

## feedback

Creates the order feedback, or updates it; `None` fields keep their values.

```rust
pub async fn feedback(&self, id: u64, params: &FeedbackParams) -> Result<Feedback>
```

`FeedbackParams { rating: Option<bool>, review: Option<String> }`; `review` is 4–255 characters. `Feedback`: `{ id, order_id, rating, review, created_at, updated_at }`.

```rust
let params = FeedbackParams { rating: Some(true), review: Some("Stable and fast".into()) };
client.orders().feedback(id, &params).await?;
```

Errors: `Validation`.
