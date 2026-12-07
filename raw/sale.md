# Sale

> Catalog, pools, purchases, batch orders, stock subscriptions and deferred orders — client.sale().

The sale part of the cabinet API (`https://onlineproxy.io/api/v1`). Prices are grouped into pools: one per period, country, type and price. Buy at a pool `price` exactly.

Purchases take a `ProxyFilter` (lists, empty = any, plus `city_rotation`); empty lists are not sent. The server echoes stored filters as `SaleFilters` (every key present, `city_rotation: bool`).

All methods except `catalog` and `countries` need a token and can fail with `ApiErrorKind::Auth`, `Banned`, `RateLimit` (120 requests per minute) and `Error::Transport`.

## catalog

Public price overview per country. No token needed.

```rust
pub async fn catalog(&self) -> Result<Vec<CatalogItem>>
```

`CatalogItem`: `{ country, types: Vec<CatalogTypePrice>, periods: Vec<CatalogPeriod> }`, `CatalogTypePrice { type, price: Option<String> }` (`None` when not in stock), `CatalogPeriod { period, types }`.

```rust
let catalog = client.sale().catalog().await?;
```

## countries

Country codes enabled for the catalog, sorted. No token needed. Not the list of countries in stock.

```rust
pub async fn countries(&self) -> Result<Vec<String>>
```

```rust
let codes = client.sale().countries().await?; // ["AD", "AE", …]
```

## pools

Sale pools with the stock at each price.

```rust
pub async fn pools(&self, filter: &ProxyFilter, params: &PoolsParams) -> Result<Vec<Pool>>
```

`PoolsParams { period: Option<u32> (1, 7, 14, 30), city_rotation: Option<bool> }`. `Pool`: `{ filters: { geo_country, type }, count, price, period }`.

```rust
let filter = ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() };
let pools = client.sale().pools(&filter, &PoolsParams { period: Some(7), ..PoolsParams::default() }).await?;
```

Errors: `Validation`.

## offer

What `count` purchases of a pool would get. Here the type is a single value.

```rust
pub async fn offer(&self, params: &OfferParams) -> Result<Offer>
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
        type
      </code>
    </td>
    
    <td>
      <code>
        ProxyType
      </code>
    </td>
    
    <td>
      Required, single.
    </td>
  </tr>
  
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
      Pool filters; its <code>
        type
      </code>
      
       list is ignored.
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
      Days: 1, 7, 14 or 30.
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
      A pool price.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        count
      </code>
    </td>
    
    <td>
      <code>
        u32
      </code>
    </td>
    
    <td>
      1–10.
    </td>
  </tr>
</tbody>
</table>

`Offer`: `{ geo_city, geo_operator, rotate: Option<OfferRotate { configurable, freq }>, network, vpn, fingerprint_supported }`.

```rust
let params = OfferParams {
    r#type: ProxyType::Shared,
    filters: ProxyFilter { geo_country: vec!["US".into()], ..ProxyFilter::default() },
    period: 7,
    price: "5.00".into(),
    count: 2,
};
let offer = client.sale().offer(&params).await?;
```

Errors: `Other` 400 `No proxies available to order` (no pool at this price or not enough stock), `Validation`.

## order_many

Buys one proxy from a pool and debits the balance (bonus balance first, up to 30 % of the price). Synchronous: returns the created order.

```rust
pub async fn order_many(&self, params: &SaleOrderParams) -> Result<Order>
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
      Pool filters.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        period
      </code>
      
      , <code>
        price
      </code>
    </td>
    
    <td>
      <code>
        u32
      </code>
      
      , <code>
        String
      </code>
    </td>
    
    <td>
      The pool's period and exact price.
    </td>
  </tr>
  
  <tr>
    <td>
      <code>
        proxy_id
      </code>
      
      , <code>
        referrer_shop_id
      </code>
    </td>
    
    <td>
      <code>
        Option<u64>
      </code>
      
      , <code>
        Option<String>
      </code>
    </td>
    
    <td>
      Showcase purchase of a seller's proxy: both together.
    </td>
  </tr>
</tbody>
</table>

```rust
let params = SaleOrderParams {
    filters: ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() },
    period: 1,
    price: "2.50".into(),
    ..SaleOrderParams::default()
};
let order = client.sale().order_many(&params).await?;
```

Errors: `Other` 400 `Insufficient funds.` / `No proxies available to order`, `Other` with status 200 for a billing error (`Payment not found!`), `Validation`.

## batch_order

Queues the purchase of 2–10 proxies from one pool. A background job buys them; the created orders carry `batch_order_id`.

```rust
pub async fn batch_order(&self, params: &BatchOrderParams) -> Result<BatchOrder>
```

`BatchOrderParams { filters, period, price, count }`. `BatchOrder`: `{ id, user_id, filters, period, price, count, status, created_at, updated_at }`; `status` is `new` in this answer.

```rust
let params = BatchOrderParams {
    filters: ProxyFilter { geo_country: vec!["US".into()], ..ProxyFilter::default() },
    period: 7,
    price: "5.00".into(),
    count: 3,
};
let batch = client.sale().batch_order(&params).await?;
```

Errors: `Other` 400 `Insufficient funds.` / `No proxies available to order`, `Other` status 200 (billing), `Validation`.

## subscribe

E-mail notification once matching proxies are in stock.

```rust
pub async fn subscribe(&self, params: &SubscribeParams) -> Result<Subscription>
```

`SubscribeParams { filters, period: Option<u32>, email }`. An identical open subscription is returned unchanged. `Subscription`: `{ id, user_id, email, filters, period, check_at, satisfied_at, created_at, updated_at }`.

```rust
let params = SubscribeParams {
    filters: ProxyFilter { geo_country: vec!["FR".into()], ..ProxyFilter::default() },
    email: "me@example.com".into(),
    ..SubscribeParams::default()
};
let subscription = client.sale().subscribe(&params).await?;
```

Errors: `Other` 400 `Proxy in stock` (buy instead), `RateLimit` with `retry_after: None` at 25 subscriptions, `Validation`.

## deferred_orders

Your deferred orders, not paginated.

```rust
pub async fn deferred_orders(&self, params: &DeferredOrdersParams) -> Result<Vec<DeferredOrder>>
```

`DeferredOrdersParams { status: Option<DeferredOrderStatus>, recent: Option<bool> }`: `recent: Some(true)` — only those updated within 30 minutes. `DeferredOrderStatus`: `New`, `Pending`, `Success`, `Missing`, `LowBalance`, `Failed`, `Expired`.

```rust
let params = DeferredOrdersParams { status: Some(DeferredOrderStatus::Pending), ..DeferredOrdersParams::default() };
let pending = client.sale().deferred_orders(&params).await?;
```

## create_deferred_order

Saves a purchase to run after a balance top-up that references its id. No balance check, no debit now.

```rust
pub async fn create_deferred_order(&self, params: &SaleOrderParams) -> Result<DeferredOrder>
```

`DeferredOrder`: `{ id, user_id, payment_order_id, shop_user_id, proxy_id, filters, period, price, test_allow_real, status, order_id, created_at, updated_at }`.

```rust
let params = SaleOrderParams {
    filters: ProxyFilter { geo_country: vec!["DE".into()], ..ProxyFilter::default() },
    period: 30,
    price: "40.00".into(),
    ..SaleOrderParams::default()
};
let deferred = client.sale().create_deferred_order(&params).await?;
```

Errors: `Other` 400 `No proxies available to order` (no pool at this price), `Validation`.
