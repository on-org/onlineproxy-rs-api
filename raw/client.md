# Client API

> Balance, tariffs, buying one proxy, managing and rotating proxies — client.client().

The Client API (`https://onlineproxy.io/api/client/v1`) is the minimal integration: check prices, buy one proxy, manage it. A proxy here is the same object as an order in [`client.orders()`](/orders): `proxy.id` works there too.

`ProxyFilter`: `{ geo_country, geo_region, geo_city, geo_operator: Vec<String>, type: Vec<ProxyType>, protocol: Vec<Protocol>, city_rotation: Option<bool> }` — lists, empty = any value. `city_rotation` is sent only by purchases.

`Proxy`: `{ id, login, password, protocol, host, port, geo_country, geo_city, geo_operator, private, rotate_ip_url, rotate_ip_freq, rotate_ip_freq_options, city_rotation, rotate_city_freq, start_at, stop_at }`. `login`/`password`/`geo_city`/`geo_operator` are `Option`s; `rotate_ip_url` is `None` when the IP cannot be rotated on demand.

All methods can fail with `ApiErrorKind::Auth` (401), `Banned` (456), `RateLimit` (429, 60 requests per minute) and `Error::Transport`. Blocking: the same methods without `.await`.

## balance

Account balance in USD.

```rust
pub async fn balance(&self) -> Result<Balance>
```

`balance` is a decimal string with 2 decimals, negative when below zero.

```rust
let balance = client.client().balance().await?.balance; // "97.50"
```

## filters

Filter values of the proxies available for purchase under the given filters.

```rust
pub async fn filters(&self, filter: &ProxyFilter) -> Result<AvailableFilters>
```

`AvailableFilters`: `{ geo_country: Vec<Option<String>>, geo_region: Vec<Option<String>>, geo_city: Vec<FilterCity>, geo_operator: Vec<FilterOperator>, type, protocol }`. The server may send any list as an object with numeric keys (`{"0": "RU", "2": "BG"}`); the client always returns `Vec`s, in key order.

```rust
let filter = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
let cities = client.client().filters(&filter).await?.geo_city;
```

Errors: `Validation` for malformed filters.

## tariffs

Purchase periods under the filters with their current minimum price.

```rust
pub async fn tariffs(&self, filter: &ProxyFilter) -> Result<Vec<Tariff>> // Tariff { period: u32, price: String }
```

Empty when nothing is available. Pass `period` and `price` unchanged to `order`.

```rust
let filter = ProxyFilter {
    geo_country: vec!["DE".into()],
    r#type: vec![ProxyType::Private],
    ..ProxyFilter::default()
};
let tariffs = client.client().tariffs(&filter).await?;
```

## order

Buys one proxy and charges the balance. Not idempotent: each call buys a new proxy.

```rust
pub async fn order(&self, params: &OrderProxyParams) -> Result<Proxy>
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
        filters
      </code>
    </td>
    
    <td>
      <code>
        ProxyFilter
      </code>
    </td>
    
    <td>
      Use the same filters as for <code>
        tariffs
      </code>
      
      ; <code>
        city_rotation: Some(true)
      </code>
      
       — only proxies with city rotation.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        period
      </code>
    </td>
    
    <td>
      <code>
        u32
      </code>
    </td>
    
    <td>
      Days, a <code>
        period
      </code>
      
       of <code>
        tariffs()
      </code>
      
      .
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        price
      </code>
    </td>
    
    <td>
      <code>
        String
      </code>
    </td>
    
    <td>
      Must equal the current <code>
        price
      </code>
      
       of that period for the same filters (higher too is refused).
    </td>
  </tr>
</tbody>
</table>

```rust
let params = OrderProxyParams {
    filters: ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() },
    period: 1,
    price: "2.50".into(),
};
let proxy = client.client().order(&params).await?;
```

Errors: `Other` 400 `No proxies available to order` (nothing matches, or the price is not the current one) or `Low Balance`; `Validation` (a missing period).

## proxies

Your proxies, without pagination, in no guaranteed order.

```rust
pub async fn proxies(&self, expired: Option<bool>) -> Result<Vec<Proxy>>
```

Default: active proxies. `Some(true)`: only finished ones (expired or refunded). Proxies of auto-renewal orders that have not started are in neither list.

```rust
let active = client.client().proxies(None).await?;
let finished = client.client().proxies(Some(true)).await?;
```

## proxy

One proxy, in any state.

```rust
pub async fn proxy(&self, id: u64) -> Result<Proxy>
```

```rust
let proxy = client.client().proxy(id).await?;
```

Errors: `NotFound`, `Auth` 403 (another account's proxy).

## update_proxy

Changes the automatic IP and city rotation frequency. `0` disables it; `None` fields are not sent.

```rust
pub async fn update_proxy(&self, id: u64, params: &UpdateProxyParams) -> Result<Proxy>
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
      Minutes, 0–60. Non-zero needs <code>
        rotate_ip_url
      </code>
      
      .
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
      Hours: 0, 2, 8, 12 or 24. Non-zero needs <code>
        city_rotation
      </code>
      
      .
    </td>
  </tr>
</tbody>
</table>

```rust
let params = UpdateProxyParams { rotate_ip_freq: Some(5), ..UpdateProxyParams::default() };
let proxy = client.client().update_proxy(id, &params).await?;
```

Errors: `Validation` (out of range, unsupported rotation), `Other` 400 `Proxy expired.`, `NotFound`.

## rotate_city

Queues a change of the proxy server within the same city. Once per 180 s per proxy.

```rust
pub async fn rotate_city(&self, id: u64) -> Result<()>
```

```rust
client.client().rotate_city(id).await?;
```

Errors: `RateLimit` (cooldown; `retry_after` holds the seconds left), `Other` 400 (no city rotation, or not active).

## fingerprint_profiles

TCP-fingerprint profiles a private proxy supports, and the current one.

```rust
pub async fn fingerprint_profiles(&self, id: u64) -> Result<FingerprintProfiles> // { profiles: Vec<String>, current: Option<String> }
```

```rust
let profiles = client.client().fingerprint_profiles(id).await?;
println!("{:?}, current {:?}", profiles.profiles, profiles.current);
```

Errors: `Other` 400 `Provider doesn't support fingerprint.` (shared proxy or provider without fingerprints).

## set_fingerprint

Sets the TCP-fingerprint profile, or resets it to the provider default with `None`.

```rust
pub async fn set_fingerprint(&self, id: u64, value: Option<&str>) -> Result<()>
```

```rust
client.client().set_fingerprint(id, Some("Windows 7")).await?;
client.client().set_fingerprint(id, None).await?;
```

Errors: `Validation` (`Invalid fingerprint value.`), `Other` 400 (not active, provider error).

## rotate

Queues an IP rotation of the proxy. Once per 120 s per proxy. Authorized by the proxy's rotation token, not by the API token: no `Authorization` header is sent.

```rust
pub async fn rotate(&self, token_or_url: &str) -> Result<()>
```

Pass the whole `rotate_ip_url` or its `token` value. Anyone with that URL can rotate the IP: keep it secret.

```rust
let proxy = client.client().proxy(id).await?;
if let Some(url) = &proxy.rotate_ip_url {
    client.client().rotate(url).await?;
}
```

`Ok(())` means the rotation is queued, not done. Errors: `RateLimit` (cooldown), `Other` 400 `Proxy expired or doesn't exist.`, `Validation` (a missing or malformed token).
