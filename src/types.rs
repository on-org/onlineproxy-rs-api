//! Wire types and parameters.
//!
//! Models mirror the schemas of the OnlineProxy OpenAPI specs (`client-v1.yml`, `public-v1.yml`): snake_case
//! field names as the server sends them, nullable fields as `Option`. Money stays a decimal string
//! ([`Money`], `"2.50"`) — never a float — except [`Payment`] amounts and [`Fee::percent`], which the server
//! sends as numbers; dates stay ISO-8601 strings. One client-side normalisation: the lists of
//! `client().filters()`, which the server may send as objects with numeric keys, become `Vec`s. The
//! `{data: …}` wrapper of `api/v1` answers is removed, except for the paginated `orders().list()`.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Decimal string with 2 fraction digits, USD, e.g. `"2.50"`.
pub type Money = String;

/// Proxy type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyType {
    /// One user per proxy.
    Private,
    /// Shared with other users.
    Shared,
}

impl ProxyType {
    /// `private` or `shared`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Private => "private",
            Self::Shared => "shared",
        }
    }
}

impl fmt::Display for ProxyType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Proxy protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    /// HTTP(S) proxy.
    Http,
    /// SOCKS5 proxy.
    Socks5,
}

impl Protocol {
    /// `http` or `socks5`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Http => "http",
            Self::Socks5 => "socks5",
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Proxy filters. Every list: empty = any value.
///
/// ```
/// use onlineproxy_rs_api::types::{ProxyFilter, ProxyType};
///
/// let filter = ProxyFilter {
///     geo_country: vec!["DE".into()],
///     r#type: vec![ProxyType::Private],
///     ..ProxyFilter::default()
/// };
/// assert!(filter.city_rotation.is_none());
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyFilter {
    /// Countries, uppercase ISO 3166-1 alpha-2 (`geo_country`).
    pub geo_country: Vec<String>,
    /// Region names (`geo_region`).
    pub geo_region: Vec<String>,
    /// City names (`geo_city`).
    pub geo_city: Vec<String>,
    /// Mobile operator names (`geo_operator`).
    pub geo_operator: Vec<String>,
    /// Proxy types.
    pub r#type: Vec<ProxyType>,
    /// Protocols.
    pub protocol: Vec<Protocol>,
    /// Purchases only (`order`, `sale().order_many`, `batch_order`, `subscribe`, `create_deferred_order`,
    /// `offer`): `Some(true)` — only proxies with city rotation. Not sent by `filters`, `tariffs` and
    /// `pools` (`pools` has [`PoolsParams::city_rotation`]).
    pub city_rotation: Option<bool>,
}

impl ProxyFilter {
    /// `true` when nothing is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// A city of [`AvailableFilters`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterCity {
    /// City.
    pub geo_city: String,
    /// Its country.
    pub geo_country: String,
}

/// An operator of [`AvailableFilters`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterOperator {
    /// Operator.
    pub geo_operator: String,
    /// Its country.
    pub geo_country: String,
}

// ----- client (Client API) -----

/// `client().balance()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Balance {
    /// Balance in USD; negative when below zero.
    pub balance: Money,
}

/// `client().filters()`: lists normalized to `Vec`s (the server may send objects with numeric keys).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableFilters {
    /// May contain `None` (a device without a country).
    #[serde(deserialize_with = "crate::de::listish")]
    pub geo_country: Vec<Option<String>>,
    /// May contain `None` (a device without a region).
    #[serde(deserialize_with = "crate::de::listish")]
    pub geo_region: Vec<Option<String>>,
    /// Cities with their countries.
    #[serde(deserialize_with = "crate::de::listish")]
    pub geo_city: Vec<FilterCity>,
    /// Operators with their countries.
    #[serde(deserialize_with = "crate::de::listish")]
    pub geo_operator: Vec<FilterOperator>,
    /// Proxy types.
    #[serde(deserialize_with = "crate::de::listish")]
    pub r#type: Vec<ProxyType>,
    /// Protocols.
    #[serde(deserialize_with = "crate::de::listish")]
    pub protocol: Vec<Protocol>,
}

/// A period with its current minimum price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tariff {
    /// Days.
    pub period: u32,
    /// Minimum price for the period: pass it unchanged to `client().order`.
    pub price: Money,
}

/// A purchased proxy (Client API `ProxyResource`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proxy {
    /// Order id.
    pub id: u64,
    /// Login; `None` without authorization by login.
    pub login: Option<String>,
    /// Password.
    pub password: Option<String>,
    /// Protocol.
    pub protocol: Protocol,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u32,
    /// Country, ISO 3166-1 alpha-2.
    pub geo_country: String,
    /// City.
    pub geo_city: Option<String>,
    /// Mobile operator.
    pub geo_operator: Option<String>,
    /// `true` for a private proxy.
    pub private: bool,
    /// `/rotate` URL with the proxy token; `None` when IP rotation on demand is not supported. Keep it
    /// secret.
    pub rotate_ip_url: Option<String>,
    /// Automatic IP rotation, minutes (0–60); `0` — off.
    pub rotate_ip_freq: u32,
    /// Fixed intervals enforced by the provider; `None` when configurable via `rotate_ip_freq` or
    /// unsupported.
    pub rotate_ip_freq_options: Option<Vec<u32>>,
    /// Server rotation within the city is supported.
    pub city_rotation: bool,
    /// City rotation frequency, hours: 0 (off), 2, 8, 12 or 24.
    pub rotate_city_freq: u32,
    /// Start, ISO-8601.
    pub start_at: String,
    /// End, ISO-8601.
    pub stop_at: String,
}

/// `client().order(…)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrderProxyParams {
    /// Filters; empty = any.
    pub filters: ProxyFilter,
    /// Days.
    pub period: u32,
    /// Must equal the current `price` of `client().tariffs()` for the same filters.
    pub price: Money,
}

/// `client().update_proxy(…)`. `None` keeps the value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateProxyParams {
    /// Minutes, 0–60; `0` — off.
    pub rotate_ip_freq: Option<u32>,
    /// Hours: 0 (off), 2, 8, 12 or 24.
    pub rotate_city_freq: Option<u32>,
}

/// `client().fingerprint_profiles(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FingerprintProfiles {
    /// Values accepted by `set_fingerprint`.
    pub profiles: Vec<String>,
    /// `None` — the provider default.
    pub current: Option<String>,
}

// ----- sale -----

/// Price of a proxy type in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogTypePrice {
    /// Proxy type.
    pub r#type: ProxyType,
    /// `None` — not in stock.
    pub price: Option<Money>,
}

/// Prices of one period in the catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPeriod {
    /// 1, 7 or 30.
    pub period: u32,
    /// `shared`, then `private`.
    pub types: Vec<CatalogTypePrice>,
}

/// One country of `sale().catalog()`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogItem {
    /// Country, ISO 3166-1 alpha-2.
    pub country: String,
    /// `shared`, then `private`: the minimum over the periods.
    pub types: Vec<CatalogTypePrice>,
    /// Periods 1, 7, 30 in this order.
    pub periods: Vec<CatalogPeriod>,
}

/// Country and type of a [`Pool`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PoolFilters {
    /// Country.
    pub geo_country: String,
    /// Type.
    pub r#type: ProxyType,
}

/// One item of `sale().pools()`: a period, country, type and price with the stock at that price.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pool {
    /// Country and type.
    pub filters: PoolFilters,
    /// Proxies available at this price.
    pub count: u32,
    /// Pass it unchanged to `sale().order_many` / `sale().batch_order`.
    pub price: Money,
    /// Days: 1, 7, 14 or 30.
    pub period: u32,
}

/// `sale().pools(…)` options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PoolsParams {
    /// Days: 1, 7, 14 or 30; `None` — all.
    pub period: Option<u32>,
    /// `Some(true)` — only offers with city rotation.
    pub city_rotation: Option<bool>,
}

/// `sale().offer(…)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferParams {
    /// The proxy type (required, a single value here; `filters.type` is ignored).
    pub r#type: ProxyType,
    /// The other filters, incl. `city_rotation`.
    pub filters: ProxyFilter,
    /// Days: 1, 7, 14 or 30.
    pub period: u32,
    /// A pool price.
    pub price: Money,
    /// 1–10.
    pub count: u32,
}

/// IP rotation of an [`Offer`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfferRotate {
    /// The interval is configurable.
    pub configurable: bool,
    /// Fixed intervals, minutes; `None` when configurable.
    pub freq: Option<Vec<u32>>,
}

/// `sale().offer(…)`: what the purchases would get.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Cities.
    pub geo_city: Vec<String>,
    /// Operators.
    pub geo_operator: Vec<String>,
    /// `None` when unknown.
    pub rotate: Option<OfferRotate>,
    /// `3g`, `4g`, `5g`.
    pub network: Vec<String>,
    /// VPN config available.
    pub vpn: bool,
    /// TCP fingerprint can be set.
    pub fingerprint_supported: bool,
}

/// `sale().order_many(…)` and `sale().create_deferred_order(…)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SaleOrderParams {
    /// Filters; empty = any.
    pub filters: ProxyFilter,
    /// Days: 1, 7, 14 or 30.
    pub period: u32,
    /// A pool `price` from `sale().pools()`.
    pub price: Money,
    /// Showcase purchase: together with `referrer_shop_id`.
    pub proxy_id: Option<u64>,
    /// Showcase purchase: together with `proxy_id`.
    pub referrer_shop_id: Option<String>,
}

/// `sale().batch_order(…)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BatchOrderParams {
    /// Filters; empty = any.
    pub filters: ProxyFilter,
    /// Days: 1, 7, 14 or 30.
    pub period: u32,
    /// A pool price.
    pub price: Money,
    /// 2–10.
    pub count: u32,
}

/// `sale().subscribe(…)`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SubscribeParams {
    /// Filters; empty = any.
    pub filters: ProxyFilter,
    /// `None` — any period.
    pub period: Option<u32>,
    /// Where to send the notification.
    pub email: String,
}

/// Filters as the server stores them: every key present, empty list = any.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaleFilters {
    /// Countries.
    pub geo_country: Vec<String>,
    /// Regions.
    pub geo_region: Vec<String>,
    /// Cities.
    pub geo_city: Vec<String>,
    /// Operators.
    pub geo_operator: Vec<String>,
    /// Types.
    pub r#type: Vec<ProxyType>,
    /// Protocols.
    pub protocol: Vec<Protocol>,
    /// Only proxies with city rotation.
    pub city_rotation: bool,
}

/// `sale().batch_order(…)`: the queued purchase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchOrder {
    /// Batch id; the bought orders carry it as `batch_order_id`.
    pub id: u64,
    /// Buyer.
    pub user_id: u64,
    /// Filters.
    pub filters: SaleFilters,
    /// Days.
    pub period: u32,
    /// Price of one proxy.
    pub price: Money,
    /// Proxies to buy.
    pub count: u32,
    /// `new` (always in the create response), `in_progress`, `success`, `low_balance`, `out_of_stock`,
    /// `failed`, `expired`, `timeout`.
    pub status: String,
    /// ISO-8601.
    pub created_at: String,
    /// ISO-8601.
    pub updated_at: String,
}

/// `sale().subscribe(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscription {
    /// Id.
    pub id: u64,
    /// Subscriber.
    pub user_id: u64,
    /// Where the notification goes.
    pub email: String,
    /// Filters.
    pub filters: SaleFilters,
    /// `None` — any period.
    pub period: Option<u32>,
    /// Last stock check.
    pub check_at: Option<String>,
    /// When matching proxies appeared.
    pub satisfied_at: Option<String>,
    /// ISO-8601.
    pub created_at: String,
    /// ISO-8601.
    pub updated_at: String,
}

/// Status of a [`DeferredOrder`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeferredOrderStatus {
    /// Waiting for the top-up.
    New,
    /// Being bought.
    Pending,
    /// Bought; see `order_id`.
    Success,
    /// Nothing matched.
    Missing,
    /// Not enough money after the top-up.
    LowBalance,
    /// Failed.
    Failed,
    /// Expired.
    Expired,
}

impl DeferredOrderStatus {
    /// The wire value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Pending => "pending",
            Self::Success => "success",
            Self::Missing => "missing",
            Self::LowBalance => "low_balance",
            Self::Failed => "failed",
            Self::Expired => "expired",
        }
    }
}

impl fmt::Display for DeferredOrderStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// `sale().deferred_orders(…)` options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeferredOrdersParams {
    /// Only this status.
    pub status: Option<DeferredOrderStatus>,
    /// `Some(true)` — only those updated within the last 30 minutes.
    pub recent: Option<bool>,
}

/// A purchase saved to run after a balance top-up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeferredOrder {
    /// Id.
    pub id: u64,
    /// Buyer.
    pub user_id: u64,
    /// The top-up that runs it.
    pub payment_order_id: Option<u64>,
    /// Showcase seller.
    pub shop_user_id: Option<u64>,
    /// Showcase proxy.
    pub proxy_id: Option<u64>,
    /// Filters.
    pub filters: SaleFilters,
    /// Days.
    pub period: u32,
    /// Price of one proxy.
    pub price: Money,
    /// Backend test hook; always `false` for customers.
    pub test_allow_real: bool,
    /// Status.
    pub status: DeferredOrderStatus,
    /// The bought order once `success`.
    pub order_id: Option<u64>,
    /// ISO-8601.
    pub created_at: String,
    /// ISO-8601.
    pub updated_at: String,
}

// ----- orders -----

/// An order (`OrderResource`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Order {
    /// Order id (the same as the Client API proxy id).
    pub id: u64,
    /// Proxy id.
    pub proxy_id: u64,
    /// Buyer.
    pub user_id: u64,
    /// Login.
    pub login: String,
    /// Password.
    pub password: String,
    /// Protocol.
    pub protocol: Protocol,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u32,
    /// `IPv4` or `IPv6`.
    pub ip_version: String,
    /// `true` for a private proxy.
    pub private: bool,
    /// Country.
    pub geo_country: String,
    /// Region.
    pub geo_region: Option<String>,
    /// City.
    pub geo_city: Option<String>,
    /// Operator.
    pub geo_operator: Option<String>,
    /// `None` unless the order supports configurable IP rotation.
    pub rotate_ip_token: Option<String>,
    /// Automatic IP rotation, minutes; `0` — off.
    pub rotate_ip_freq: u32,
    /// Last IP rotation.
    pub ip_rotated_at: Option<String>,
    /// Server rotation within the city is supported.
    pub city_rotation: bool,
    /// City rotation frequency, hours: 0 (off), 2, 8, 12 or 24.
    pub rotate_city_freq: u32,
    /// Last city rotation.
    pub city_rotated_at: Option<String>,
    /// Last credentials change.
    pub credentials_changed_at: Option<String>,
    /// When the buyer saw the last credentials change.
    pub credentials_change_seen_at: Option<String>,
    /// TCP fingerprint profile; `None` — provider default.
    pub fingerprint: Option<String>,
    /// Price paid.
    pub price: Money,
    /// Service fee.
    pub fee: Money,
    /// Seller income.
    pub income: Money,
    /// Bonus part of the payment.
    pub bonus: Option<Money>,
    /// Auto-renewal period, days; `None` — off.
    pub prolong_period: Option<u32>,
    /// `success`, `low_balance`, `missing`, `out_of_stock`, `failed`.
    pub prolong_status: Option<String>,
    /// The renewal order.
    pub prolong_order_id: Option<u64>,
    /// Days.
    pub period: u32,
    /// Batch order that bought it.
    pub batch_order_id: Option<u64>,
    /// End, ISO-8601.
    pub stop_at: String,
    /// ISO-8601.
    pub created_at: Option<String>,
    /// ISO-8601.
    pub updated_at: Option<String>,
}

/// The proxy of a [`BuyerOrder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderProxy {
    /// Proxy id.
    pub id: u64,
    /// Host name.
    pub hostname: Option<String>,
}

/// A bonus transaction of a [`BuyerOrder`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BonusTransaction {
    /// Id.
    pub id: u64,
    /// Bonus account.
    pub bonus_id: u64,
    /// `credit` or `debit`.
    pub r#type: String,
    /// `order`.
    pub kind: String,
    /// Amount.
    pub amount: Money,
    /// Bonus balance before.
    pub before: Money,
    /// Bonus balance after.
    pub after: Money,
    /// Order.
    pub order_id: u64,
    /// `Y-m-d H:i:s` in UTC+3, not ISO-8601.
    pub created_at: String,
}

/// Cashback of a [`BuyerOrder`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cashback {
    /// Id.
    pub id: u64,
    /// Order.
    pub order_id: u64,
    /// Percent.
    pub percent: Option<f64>,
    /// Refunded.
    pub refund: Money,
    /// Written off.
    pub write_off: Money,
    /// User.
    pub user_id: Option<u64>,
    /// ISO-8601.
    pub created_at: Option<String>,
    /// ISO-8601.
    pub updated_at: Option<String>,
}

/// An order of `orders().list()`: [`Order`] plus loaded relations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuyerOrder {
    /// The order.
    #[serde(flatten)]
    pub order: Order,
    /// Its proxy.
    pub proxy: OrderProxy,
    /// Cashback.
    pub cashback: Option<Cashback>,
    /// Bonus spent.
    pub debit_bonus_transaction: Option<BonusTransaction>,
    /// Bonus credited.
    pub credit_bonus_transaction: Option<BonusTransaction>,
}

/// `links` of a [`Page`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLinks {
    /// First page.
    pub first: String,
    /// Last page.
    pub last: String,
    /// Previous page.
    pub prev: Option<String>,
    /// Next page.
    pub next: Option<String>,
}

/// One link of [`PageMeta::links`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageMetaLink {
    /// URL; `None` for a disabled link.
    pub url: Option<String>,
    /// Label (`1`, `&laquo; Previous`, …).
    pub label: String,
    /// Page number.
    #[serde(default)]
    pub page: Option<u32>,
    /// Current page.
    pub active: bool,
}

/// `meta` of a [`Page`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageMeta {
    /// Page number, from 1.
    pub current_page: u32,
    /// `None` on an empty page.
    pub from: Option<u32>,
    /// Last page.
    pub last_page: u32,
    /// Page links.
    pub links: Vec<PageMetaLink>,
    /// URL without the query.
    pub path: String,
    /// Items per page (15).
    pub per_page: u32,
    /// `None` on an empty page.
    pub to: Option<u32>,
    /// Items on all pages.
    pub total: u32,
}

/// Laravel paginator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page<T> {
    /// Items of this page.
    pub data: Vec<T>,
    /// Page URLs.
    pub links: PageLinks,
    /// Counters.
    pub meta: PageMeta,
}

/// `orders().list(…)` options.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OrdersListParams {
    /// Created at or after; prefer ISO-8601 with an offset (no offset = UTC+3).
    pub from: Option<String>,
    /// Created at or before.
    pub to: Option<String>,
    /// Page, from 1.
    pub page: Option<u32>,
}

/// `orders().update(…)`. `None` keeps the value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateOrderParams {
    /// Minutes, 0–60; `0` — off.
    pub rotate_ip_freq: Option<u32>,
    /// Hours: 0 (off), 2, 8, 12 or 24.
    pub rotate_city_freq: Option<u32>,
    /// Auto-renewal period, days; `Some(None)` turns auto-renewal off.
    pub prolong_period: Option<Option<u32>>,
}

/// `orders().rotate(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderRotation {
    /// Seconds until the next rotation is allowed.
    pub rotate_ip_available_in: u64,
}

/// `orders().credentials(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Credentials {
    /// Protocol.
    pub protocol: Protocol,
    /// Host.
    pub host: String,
    /// Port.
    pub port: u32,
    /// Login.
    pub login: String,
    /// Password.
    pub password: String,
}

/// `orders().external_ip(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExternalIp {
    /// IPv4 or IPv6.
    pub ip: String,
}

/// A downloaded VPN configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VpnConfig {
    /// `text/plain` (`.ovpn`) or `application/zip`.
    pub content_type: String,
    /// From `Content-Disposition`, e.g. `config.ovpn`; `None` when absent.
    pub filename: Option<String>,
    /// The file.
    pub bytes: Vec<u8>,
}

/// A changed value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change<T> {
    /// Before.
    pub from: T,
    /// After.
    pub to: T,
}

/// Changed attributes of a [`ProtocolChange`]; unchanged ones are `None`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolChanges {
    /// Protocol.
    pub protocol: Option<Change<Protocol>>,
    /// Login.
    pub login: Option<Change<String>>,
    /// Password.
    pub password: Option<Change<String>>,
    /// Host.
    pub host: Option<Change<String>>,
    /// Port.
    pub port: Option<Change<u32>>,
    /// Proxy.
    pub proxy_id: Option<Change<u64>>,
}

/// `orders().change_protocol(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProtocolChange {
    /// Id.
    pub id: u64,
    /// Order.
    pub order_id: u64,
    /// Apply the `to` values.
    pub changes: ProtocolChanges,
    /// ISO-8601.
    pub created_at: String,
    /// ISO-8601.
    pub updated_at: String,
}

/// Changed credentials of a [`ProxyRecovery`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryChanges {
    /// Login.
    pub login: Option<Change<String>>,
    /// Password.
    pub password: Option<Change<String>>,
    /// Host.
    pub host: Option<Change<String>>,
    /// Port.
    pub port: Option<Change<u32>>,
}

/// A recovery of a non-working private proxy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyRecovery {
    /// Id.
    pub id: u64,
    /// Order.
    pub order_id: u64,
    /// Replacing the equipment or the proxy is allowed.
    pub replace_allowed: bool,
    /// `new`, `precheck`, `reboot`, `postcheck`, `replace`.
    pub state: String,
    /// Precheck result.
    pub precheck: Option<bool>,
    /// `success`, `throttle`, `fail`.
    pub reboot: Option<String>,
    /// Postcheck result.
    pub postcheck: Option<bool>,
    /// `equipment`, `proxy`, `out_of_stock`.
    pub replace: Option<String>,
    /// `None` unless replaced; empty (all `None`) when nothing changed.
    #[serde(deserialize_with = "crate::de::php_object")]
    #[serde(default)]
    pub replace_changes: Option<RecoveryChanges>,
    /// `success`, `fail`, `expired`; `None` while in progress.
    pub status: Option<String>,
    /// Support ticket.
    pub ticket_id: Option<u64>,
    /// Seconds until the next recovery is allowed.
    pub available_in: u64,
    /// ISO-8601.
    pub created_at: Option<String>,
    /// ISO-8601.
    pub updated_at: Option<String>,
}

/// `orders().feedback(…)`. `None` keeps the value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FeedbackParams {
    /// `true` — good, `false` — bad.
    pub rating: Option<bool>,
    /// 4–255 characters.
    pub review: Option<String>,
}

/// Feedback on an order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Feedback {
    /// Id.
    pub id: u64,
    /// Order.
    pub order_id: u64,
    /// `true` — good.
    pub rating: Option<bool>,
    /// Text.
    pub review: Option<String>,
    /// ISO-8601.
    pub created_at: String,
    /// ISO-8601.
    pub updated_at: String,
}

// ----- account -----

/// Money balance record. Amounts are JSON numbers here (the API's exception).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Payment {
    /// Id.
    pub id: u64,
    /// User.
    pub id_user: u64,
    /// Spent, USD.
    pub spent: f64,
    /// Income, USD.
    pub income_usd: f64,
    /// Current income.
    pub income_now: f64,
    /// ISO-8601.
    pub created_at: Option<String>,
    /// ISO-8601.
    pub updated_at: Option<String>,
    /// Balance, USD.
    pub balance: f64,
}

/// Bonus balance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bonus {
    /// Id.
    pub id: u64,
    /// User.
    pub user_id: u64,
    /// Balance.
    pub balance: Money,
    /// ISO-8601.
    pub created_at: Option<String>,
    /// ISO-8601.
    pub updated_at: Option<String>,
}

/// `account().payment()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Balances {
    /// `None` if the user has no balance record.
    pub payment: Option<Payment>,
    /// `None` until the first bonus.
    pub bonus: Option<Bonus>,
}

/// `account().check_balance(…)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceCheck {
    /// The balances cover the purchase.
    pub enough: bool,
    /// Missing amount.
    pub lack: Money,
    /// Bonus to spend.
    pub bonus_usage: Money,
    /// Bonus left after.
    pub bonus_left: Money,
    /// Bonus credited.
    pub bonus_credit: Money,
    /// Money to spend.
    pub balance_usage: Money,
    /// Money left after.
    pub balance_left: Money,
}

/// `account().fee()`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fee {
    /// Percent of the buyer price (a number).
    pub percent: f64,
    /// Minimum fee and minimum price of one proxy.
    pub min: Money,
}
