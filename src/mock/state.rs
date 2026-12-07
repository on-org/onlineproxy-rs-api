//! State of the mock backend. [`MockState`] is the single owner of everything the fake API remembers:
//! balance, offers, orders (= proxies) with their rotation times and fingerprints, recoveries, deferred
//! orders, batch orders, subscriptions, feedback, the failure queue, the request log, the id counter and
//! the clock. Handlers (`handlers.rs`) read and change it only through `&mut MockState`;
//! `MockOnlineProxy` and the transports reach it through one lock (`super::Shared`).
//!
//! Deterministic: ids, logins, ports and rotation tokens come from one counter; time is a fixed epoch
//! moved only by `advance_clock`. Money is kept in integer cents.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::transport::Method;
use crate::types::{Protocol, ProxyType};

/// What the mock sells: one offer per country and type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockOffer {
    /// ISO 3166-1 alpha-2.
    pub country: String,
    /// Proxy type.
    pub r#type: ProxyType,
    /// Mobile operator.
    pub operator: String,
    /// City.
    pub city: String,
    /// Region; `None` — the city.
    pub region: Option<String>,
    /// Protocols; a purchase gets the first one its filters allow.
    pub protocol: Vec<Protocol>,
    /// Period (days: 1, 7, 14, 30) → price of one proxy, `"2.50"`.
    pub prices: BTreeMap<u32, String>,
    /// Proxies left.
    pub stock: u32,
    /// Server rotation within the city. `None` — `true` for private, `false` for shared.
    pub city_rotation: Option<bool>,
}

impl MockOffer {
    pub(super) fn region(&self) -> &str {
        self.region.as_deref().unwrap_or(&self.city)
    }

    pub(super) fn city_rotation(&self) -> bool {
        self.city_rotation
            .unwrap_or(self.r#type == ProxyType::Private)
    }
}

/// The default offers: DE private (Vodafone, Berlin, 2.50 / 12.00 / 40.00) and US shared (Verizon,
/// New York, 0.90 / 5.00 / 18.00), both http + socks5, stock 5.
pub fn default_offers() -> Vec<MockOffer> {
    let offer =
        |country: &str, r#type, operator: &str, city: &str, region: &str, prices: [&str; 3]| {
            MockOffer {
                country: country.into(),
                r#type,
                operator: operator.into(),
                city: city.into(),
                region: Some(region.into()),
                protocol: vec![Protocol::Http, Protocol::Socks5],
                prices: [1, 7, 30]
                    .into_iter()
                    .zip(prices.map(String::from))
                    .collect(),
                stock: 5,
                city_rotation: None,
            }
        };
    vec![
        offer(
            "DE",
            ProxyType::Private,
            "Vodafone",
            "Berlin",
            "Land Berlin",
            ["2.50", "12.00", "40.00"],
        ),
        offer(
            "US",
            ProxyType::Shared,
            "Verizon",
            "New York",
            "New York",
            ["0.90", "5.00", "18.00"],
        ),
    ]
}

/// Settings of [`MockOnlineProxy`](super::MockOnlineProxy). Start from `MockOptions::default()`:
///
/// ```
/// use onlineproxy_rs_api::mock::MockOptions;
///
/// let options = MockOptions { balance: "10.00".into(), ..MockOptions::default() };
/// assert_eq!(options.api_key, "mock-key");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MockOptions {
    /// Token the mock accepts as `Authorization: Bearer <api_key>`. Default `mock-key`.
    pub api_key: String,
    /// Starting balance, USD, a decimal string with at most 2 fraction digits. Default `"100.00"`.
    pub balance: String,
    /// What is on sale. Default [`default_offers`].
    pub offers: Vec<MockOffer>,
    /// Start of the mock clock, seconds since the Unix epoch. Default `1767225600`
    /// (2026-01-01T00:00:00Z). Moves only with `advance_clock`.
    pub clock: i64,
}

/// 2026-01-01T00:00:00Z.
pub const MOCK_EPOCH: i64 = 1_767_225_600;

impl Default for MockOptions {
    fn default() -> Self {
        Self {
            api_key: "mock-key".into(),
            balance: "100.00".into(),
            offers: default_offers(),
            clock: MOCK_EPOCH,
        }
    }
}

/// A bought proxy (order) as the mock stores it. Times are seconds since the Unix epoch.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct MockOrder {
    /// Order id (= proxy id of the Client API).
    pub id: u64,
    /// Proxy id of the `api/v1` order.
    pub proxy_id: u64,
    /// Country.
    pub country: String,
    /// Region.
    pub region: String,
    /// City.
    pub city: String,
    /// Operator.
    pub operator: String,
    /// Type.
    pub r#type: ProxyType,
    /// Current protocol.
    pub protocol: Protocol,
    /// Protocols of the offer.
    pub protocols: Vec<Protocol>,
    /// `user<id>`.
    pub login: String,
    /// `pass<id>`.
    pub password: String,
    /// `proxy<id>.mock.invalid`.
    pub host: String,
    /// `10000 + id` (+10000 per protocol change).
    pub port: u32,
    /// Rotation token: `t` + 63 digits of the id.
    pub token: String,
    /// City rotation supported.
    pub city_rotation: bool,
    /// Minutes.
    pub rotate_ip_freq: u32,
    /// Hours.
    pub rotate_city_freq: u32,
    /// TCP fingerprint.
    pub fingerprint: Option<String>,
    /// Cents.
    pub price: i64,
    /// Days.
    pub period: u32,
    /// Periods of the offer, for `prolong_period` validation.
    pub periods: Vec<u32>,
    /// Auto-renewal, days.
    pub prolong_period: Option<u32>,
    /// Batch order that bought it.
    pub batch_order_id: Option<u64>,
    /// Start.
    pub start_at: i64,
    /// End.
    pub stop_at: i64,
    /// Last change.
    pub updated_at: i64,
    /// Last `rotate?token=` (120 s window).
    pub rotated_by_token_at: Option<i64>,
    /// Last `orders/{id}/rotate` (60 s window).
    pub rotated_by_order_at: Option<i64>,
    /// Last `rotate-city` (180 s window).
    pub rotated_city_at: Option<i64>,
    /// Protocol changes made (at most 2).
    pub protocol_changes: u32,
}

/// One request the mock received.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct MockRequest {
    /// GET, POST or PUT.
    pub method: Method,
    /// Path relative to `/api/`, e.g. `client/v1/balance`, `v1/sale/pools`.
    pub path: String,
    /// Query pairs as sent, in order (`geo_country[]` repeats; `lang` included).
    pub query: Vec<(String, String)>,
    /// Parsed JSON body, `None` without one.
    pub body: Option<Value>,
    /// Request headers, lowercase names.
    pub headers: BTreeMap<String, String>,
}

impl MockRequest {
    pub(super) fn new(
        method: Method,
        path: &str,
        query: Vec<(String, String)>,
        body: Option<&[u8]>,
        headers: BTreeMap<String, String>,
    ) -> Self {
        Self {
            method,
            path: path.to_string(),
            query,
            body: body.and_then(|b| serde_json::from_slice(b).ok()),
            headers,
        }
    }

    /// First value of query parameter `key`.
    pub fn query_one(&self, key: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    /// Every value of query parameter `key` (use `geo_country[]` for lists).
    pub fn query_all(&self, key: &str) -> Vec<&str> {
        self.query
            .iter()
            .filter(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// Header `name` (any case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

/// A queued failure: the next matching request answers `status` with `body`, or a non-JSON body when
/// `transport`.
#[derive(Debug, Clone)]
pub(super) struct Failure {
    pub(super) path: Option<String>,
    pub(super) status: u16,
    pub(super) body: Option<Value>,
    pub(super) transport: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Recovery {
    pub(super) id: u64,
    pub(super) order_id: u64,
    pub(super) replace_allowed: bool,
    pub(super) at: i64,
}

#[derive(Debug, Clone)]
pub(super) struct FeedbackRecord {
    pub(super) id: u64,
    pub(super) rating: Option<bool>,
    pub(super) review: Option<String>,
    pub(super) created_at: i64,
    pub(super) updated_at: i64,
}

#[derive(Debug, Clone)]
pub(super) struct Deferred {
    pub(super) id: u64,
    pub(super) filters: Value,
    pub(super) period: u32,
    pub(super) price: i64,
    pub(super) at: i64,
}

#[derive(Debug, Clone)]
pub(super) struct SubscriptionRecord {
    pub(super) id: u64,
    pub(super) email: String,
    pub(super) filters: Value,
    pub(super) period: Option<u32>,
    pub(super) at: i64,
}

pub(super) const MOCK_USER_ID: u64 = 1;
pub(super) const PERIODS: [u32; 4] = [1, 7, 14, 30];
pub(super) const FINGERPRINTS: [&str; 6] = [
    "Windows 7",
    "Windows",
    "Linux",
    "MacOS X",
    "Android",
    "iOS (low speed!)",
];

/// `"2.50"` → 250. Only plain decimals with at most 2 fraction digits; anything else is `None`.
pub(super) fn to_cents(money: &str) -> Option<i64> {
    let (sign, digits) = match money.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, money),
    };
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    let numeric = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty()
        || !numeric(whole)
        || !numeric(frac)
        || frac.len() > 2
        || (digits.contains('.') && frac.is_empty())
    {
        return None;
    }
    let whole: i64 = whole.parse().ok()?;
    let frac: i64 = format!("{frac:0<2}").parse().ok()?;
    Some(sign * (whole * 100 + frac))
}

/// 250 → `"2.50"`.
pub(super) fn from_cents(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let abs = cents.unsigned_abs();
    format!("{sign}{}.{:02}", abs / 100, abs % 100)
}

/// Days since 1970-01-01 → (year, month, day) (H. Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// (year, month, day) → days since 1970-01-01.
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `YYYY-MM-DDTHH:MM:SS.000000Z`, the form the backend sends.
pub(super) fn iso(seconds: i64) -> String {
    let (year, month, day) = civil_from_days(seconds.div_euclid(86_400));
    let secs = seconds.rem_euclid(86_400);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000000Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// `YYYY-MM-DD[(T| )HH:MM[:SS[.fff]]][Z|±HH[:]MM]` → seconds since the epoch. Without an offset the
/// time is UTC+3, as on the backend. `None` for anything else.
pub(super) fn parse_time(value: &str) -> Option<i64> {
    let num = |s: &str| -> Option<i64> {
        (!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .then(|| s.parse().ok())
            .flatten()
    };
    let date = value.get(..10)?;
    let rest = &value[10..];
    let mut parts = date.split('-');
    let (year, month, day) = (
        num(parts.next()?)?,
        num(parts.next()?)?,
        num(parts.next()?)?,
    );
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (time, zone) = match rest.find(['Z', 'z', '+', '-']) {
        Some(at) => rest.split_at(at),
        None => (rest, ""),
    };
    let mut seconds = 0;
    if !time.is_empty() {
        let time = time.strip_prefix(['T', ' '])?;
        let time = time.split('.').next()?;
        let mut hms = time.split(':');
        let h = num(hms.next()?)?;
        let m = num(hms.next()?)?;
        let s = hms.next().map_or(Some(0), num)?;
        if hms.next().is_some() || h > 23 || m > 59 || s > 59 {
            return None;
        }
        seconds = h * 3600 + m * 60 + s;
    }
    let offset = match zone {
        "" => 3 * 3600,
        "Z" | "z" => 0,
        _ => {
            let sign = if zone.starts_with('-') { -1 } else { 1 };
            let digits: String = zone[1..].chars().filter(|c| *c != ':').collect();
            if digits.len() != 4 {
                return None;
            }
            sign * (num(&digits[..2])? * 3600 + num(&digits[2..])? * 60)
        }
    };
    Some(days_from_civil(year, month, day) * 86_400 + seconds - offset)
}

/// Everything the fake backend remembers. See the module docs.
#[derive(Debug)]
pub(super) struct MockState {
    pub(super) options: MockOptions,
    start_balance: i64,
    /// Cents.
    pub(super) balance: i64,
    pub(super) offers: Vec<MockOffer>,
    pub(super) orders: BTreeMap<u64, MockOrder>,
    pub(super) recoveries: BTreeMap<u64, Recovery>,
    /// Order id → feedback.
    pub(super) feedback: BTreeMap<u64, FeedbackRecord>,
    pub(super) deferred: Vec<Deferred>,
    pub(super) subscriptions: Vec<SubscriptionRecord>,
    pub(super) requests: Vec<MockRequest>,
    pub(super) failures: Vec<Failure>,
    /// Source of every id, login, port and token.
    seq: u64,
    /// Seconds since the Unix epoch.
    pub(super) now: i64,
}

impl MockState {
    /// # Panics
    ///
    /// When `options.balance` is not a decimal string.
    pub(super) fn new(options: MockOptions) -> Self {
        let start_balance = to_cents(&options.balance).unwrap_or_else(|| {
            panic!(
                "MockOnlineProxy: balance must be a decimal string, got {:?}",
                options.balance
            )
        });
        let mut state = Self {
            start_balance,
            balance: 0,
            offers: Vec::new(),
            orders: BTreeMap::new(),
            recoveries: BTreeMap::new(),
            feedback: BTreeMap::new(),
            deferred: Vec::new(),
            subscriptions: Vec::new(),
            requests: Vec::new(),
            failures: Vec::new(),
            seq: 0,
            now: 0,
            options,
        };
        state.reset();
        state
    }

    pub(super) fn reset(&mut self) {
        self.balance = self.start_balance;
        self.offers = self.options.offers.clone();
        self.orders.clear();
        self.recoveries.clear();
        self.feedback.clear();
        self.deferred.clear();
        self.subscriptions.clear();
        self.requests.clear();
        self.failures.clear();
        self.seq = 0;
        self.now = self.options.clock;
    }

    pub(super) fn next_id(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }

    /// Remove and return the first queued failure that applies to `path`.
    pub(super) fn take_failure(&mut self, path: &str) -> Option<Failure> {
        let at = self
            .failures
            .iter()
            .position(|f| f.path.as_deref().is_none_or(|p| p == path))?;
        Some(self.failures.remove(at))
    }

    /// Whether the order is running now (not expired).
    pub(super) fn active(&self, order: &MockOrder) -> bool {
        order.stop_at > self.now
    }

    /// Buy one proxy of `self.offers[offer]` for `period` at `price` cents: stock −1, balance −price.
    pub(super) fn buy(
        &mut self,
        offer: usize,
        period: u32,
        price: i64,
        protocol: Protocol,
        batch_order_id: Option<u64>,
    ) -> MockOrder {
        let id = self.next_id();
        let now = self.now;
        let offer = &mut self.offers[offer];
        offer.stock -= 1;
        let order = MockOrder {
            id,
            proxy_id: 10_000 + id,
            country: offer.country.clone(),
            region: offer.region().to_string(),
            city: offer.city.clone(),
            operator: offer.operator.clone(),
            r#type: offer.r#type,
            protocol,
            protocols: offer.protocol.clone(),
            login: format!("user{id}"),
            password: format!("pass{id}"),
            host: format!("proxy{id}.mock.invalid"),
            port: 10_000 + id as u32,
            token: format!("t{id:0>63}"),
            city_rotation: offer.city_rotation(),
            rotate_ip_freq: 0,
            rotate_city_freq: 0,
            fingerprint: None,
            price,
            period,
            periods: PERIODS
                .into_iter()
                .filter(|p| offer.prices.contains_key(p))
                .collect(),
            prolong_period: None,
            batch_order_id,
            start_at: now,
            stop_at: now + i64::from(period) * 86_400,
            updated_at: now,
            rotated_by_token_at: None,
            rotated_by_order_at: None,
            rotated_city_at: None,
            protocol_changes: 0,
        };
        self.balance -= price;
        self.orders.insert(id, order.clone());
        order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money() {
        assert_eq!(to_cents("2.50"), Some(250));
        assert_eq!(to_cents("2.5"), Some(250));
        assert_eq!(to_cents("-0.05"), Some(-5));
        assert_eq!(to_cents("3"), Some(300));
        for bad in ["", "1.234", "x", "1.", ".5", "1,00"] {
            assert_eq!(to_cents(bad), None, "{bad}");
        }
        assert_eq!(from_cents(-5), "-0.05");
        assert_eq!(from_cents(9750), "97.50");
    }

    #[test]
    fn times() {
        assert_eq!(iso(MOCK_EPOCH), "2026-01-01T00:00:00.000000Z");
        assert_eq!(iso(MOCK_EPOCH + 86_400 + 61), "2026-01-02T00:01:01.000000Z");
        assert_eq!(parse_time("2026-01-01T00:00:00Z"), Some(MOCK_EPOCH));
        assert_eq!(parse_time("2026-01-01T03:00:00+03:00"), Some(MOCK_EPOCH));
        assert_eq!(parse_time("2026-01-01 03:00:00"), Some(MOCK_EPOCH));
        assert_eq!(parse_time("2026-01-01"), Some(MOCK_EPOCH - 3 * 3600));
        assert_eq!(parse_time("2025-12-31T21:00:00.123-0300"), Some(MOCK_EPOCH));
        for bad in ["nope", "2026-13-01", "2026-01-01T25:00", "2026-01-01X"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
    }
}
