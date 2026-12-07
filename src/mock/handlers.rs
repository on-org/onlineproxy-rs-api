//! The mock's routes: method + path (relative to `/api/`) → handler. A handler gets the state, the request
//! and the path id and returns the HTTP answer the real backend would send. Shapes follow
//! `openapi/*.yml` and the live captures; behaviour follows `CONVENTIONS.md` "Backend facts". Auth,
//! queued failures and unknown routes are the dispatcher's job (`mod.rs`), not the handlers'.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use super::state::{
    Deferred, FINGERPRINTS, FeedbackRecord, MOCK_USER_ID, MockOffer, MockOrder, MockRequest,
    MockState, PERIODS, Recovery, SubscriptionRecord, from_cents, iso, parse_time, to_cents,
};
use crate::transport::Method;
use crate::types::{Protocol, ProxyType};

/// An HTTP answer of a handler.
pub(super) struct Reply {
    pub(super) status: u16,
    /// JSON body; `None` for 204 or a text body.
    pub(super) json: Option<Value>,
    /// Non-JSON body (vpn-config).
    pub(super) text: Option<String>,
    pub(super) headers: Vec<(String, String)>,
}

pub(super) type Handler = fn(&mut MockState, &MockRequest, u64) -> Reply;

pub(super) struct Route {
    pub(super) methods: &'static [Method],
    /// Segments; `{id}` matches digits.
    pub(super) pattern: &'static str,
    pub(super) handler: Handler,
    /// Answers without a bearer token.
    pub(super) public: bool,
}

impl Route {
    /// `Some(id)` (0 without an `{id}`) when `path` matches the pattern.
    pub(super) fn matches(&self, path: &str) -> Option<u64> {
        let mut id = 0;
        let mut segments = path.split('/');
        for expected in self.pattern.split('/') {
            let segment = segments.next()?;
            if expected == "{id}" {
                if segment.is_empty() || !segment.bytes().all(|b| b.is_ascii_digit()) {
                    return None;
                }
                id = segment.parse().ok()?;
            } else if expected != segment {
                return None;
            }
        }
        segments.next().is_none().then_some(id)
    }
}

const LIST_KEYS: [&str; 6] = [
    "geo_country",
    "geo_region",
    "geo_city",
    "geo_operator",
    "type",
    "protocol",
];
const CITY_FREQS: [i64; 5] = [0, 2, 8, 12, 24];
const MIN_PRICE: i64 = 30;
const FEE_PERCENT: i64 = 30;
const PER_PAGE: usize = 15;
const SITE: &str = "https://onlineproxy.io/api/";
const MAX_SUBSCRIPTIONS: usize = 25;
const DEFERRED_STATUSES: [&str; 7] = [
    "new",
    "pending",
    "success",
    "missing",
    "low_balance",
    "failed",
    "expired",
];

// ----- replies -----

fn ok(json: Value) -> Reply {
    created(200, json)
}

fn created(status: u16, json: Value) -> Reply {
    Reply {
        status,
        json: Some(json),
        text: None,
        headers: Vec::new(),
    }
}

fn fail(status: u16, message: &str) -> Reply {
    created(status, json!({ "message": message }))
}

fn not_found(model: &str) -> Reply {
    fail(404, &format!("{model} not found."))
}

/// Validation errors in insertion order (the first one becomes the message).
#[derive(Default)]
struct Errors(Vec<(String, String)>);

impl Errors {
    fn add(&mut self, key: impl Into<String>, message: impl Into<String>) {
        self.0.push((key.into(), message.into()));
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// 422 in Laravel's shape: `message` is the first error plus "(and N more errors)".
    fn reply(self) -> Reply {
        let more = self.0.len().saturating_sub(1);
        let first = self
            .0
            .first()
            .map_or("The given data was invalid.", |(_, m)| m.as_str());
        let message = match more {
            0 => first.to_string(),
            1 => format!("{first} (and 1 more error)"),
            n => format!("{first} (and {n} more errors)"),
        };
        let mut errors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (key, msg) in &self.0 {
            errors.entry(key).or_default().push(msg);
        }
        created(422, json!({ "message": message, "errors": errors }))
    }
}

fn invalid(key: &str, message: &str) -> Reply {
    let mut errors = Errors::default();
    errors.add(key, message);
    errors.reply()
}

/// 429 for a per-proxy cooldown: remaining seconds in the message and `Retry-After`.
fn cooldown(now: i64, last: Option<i64>, window: i64) -> Option<Reply> {
    let last = last?;
    if now - last >= window {
        return None;
    }
    let left = window - (now - last);
    let mut reply = fail(
        429,
        &format!("Too many attempts. Try again in {left} seconds."),
    );
    reply.headers.push(("Retry-After".into(), left.to_string()));
    Some(reply)
}

// ----- request reading -----

fn body_of(req: &MockRequest) -> Map<String, Value> {
    match &req.body {
        Some(Value::Object(map)) => map.clone(),
        _ => Map::new(),
    }
}

const BOOL_TRUE: [&str; 4] = ["1", "true", "on", "yes"];
const BOOL_FALSE: [&str; 4] = ["0", "false", "off", "no"];

/// A filter as the backend reads it: lists by wire key, plus `city_rotation`.
#[derive(Debug, Default, Clone)]
struct WireFilter {
    lists: BTreeMap<&'static str, Vec<String>>,
    city_rotation: Option<bool>,
}

impl WireFilter {
    fn list(&self, key: &str) -> &[String] {
        self.lists.get(key).map_or(&[], Vec::as_slice)
    }

    /// As the server stores it: every key present, empty list = any.
    fn stored(&self) -> Value {
        let mut map = Map::new();
        for key in LIST_KEYS {
            map.insert(key.into(), json!(self.list(key)));
        }
        map.insert(
            "city_rotation".into(),
            json!(self.city_rotation.unwrap_or(false)),
        );
        Value::Object(map)
    }
}

fn query_filter(req: &MockRequest, prefix: Option<&str>) -> WireFilter {
    let mut f = WireFilter::default();
    for key in LIST_KEYS {
        let name = match prefix {
            Some(p) => format!("{p}[{key}][]"),
            None => format!("{key}[]"),
        };
        let values: Vec<String> = req.query_all(&name).into_iter().map(String::from).collect();
        if !values.is_empty() {
            f.lists.insert(key, values);
        }
    }
    f
}

/// `filters` of a JSON body; 422 errors when a list is not an array of strings.
fn body_filter(body: &Map<String, Value>, errors: &mut Errors) -> WireFilter {
    let mut f = WireFilter::default();
    let raw = match body.get("filters") {
        None | Some(Value::Null) => return f,
        Some(Value::Object(raw)) => raw,
        Some(_) => {
            errors.add("filters", "The filters field must be an array.");
            return f;
        }
    };
    for key in LIST_KEYS {
        match raw.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::Array(items)) if items.iter().all(Value::is_string) => {
                if !items.is_empty() {
                    let values = items
                        .iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect();
                    f.lists.insert(key, values);
                }
            }
            Some(_) => errors.add(
                format!("filters.{key}"),
                format!("The filters.{key} field must be an array."),
            ),
        }
    }
    match raw.get("city_rotation") {
        None => {}
        Some(Value::Bool(b)) => f.city_rotation = Some(*b),
        Some(other) => {
            let text = match other {
                Value::String(s) => s.clone(),
                v => v.to_string(),
            };
            if BOOL_TRUE.contains(&text.as_str()) {
                f.city_rotation = Some(true);
            } else if BOOL_FALSE.contains(&text.as_str()) {
                f.city_rotation = Some(false);
            } else {
                errors.add(
                    "filters.city_rotation",
                    "The filters.city_rotation field must be true or false.",
                );
            }
        }
    }
    f
}

/// Laravel's `integer` rule on a body or query value.
fn int_of(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok().filter(|_| {
            let digits = s.strip_prefix('-').unwrap_or(s);
            !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
        }),
        _ => None,
    }
}

fn is_blank(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty(),
        _ => false,
    }
}

fn query_value(req: &MockRequest, key: &str) -> Option<Value> {
    req.query_one(key).map(|v| Value::String(v.into()))
}

/// A money string (a JSON number is rejected): positive, ≤ 999999.99; cents.
fn price(value: Option<&Value>, errors: &mut Errors) -> i64 {
    if is_blank(value) {
        errors.add("price", "The price field is required.");
        return 0;
    }
    let cents = match value {
        Some(Value::String(s)) if !s.starts_with('-') => to_cents(s),
        _ => None,
    };
    match cents {
        Some(c) if c > 0 && c <= 99_999_999 => c,
        _ => {
            errors.add("price", "The price field format is invalid.");
            0
        }
    }
}

fn period(value: Option<&Value>, errors: &mut Errors, required: bool) -> Option<u32> {
    if is_blank(value) {
        if required {
            errors.add("period", "The period field is required.");
        }
        return None;
    }
    let p = value
        .and_then(int_of)
        .and_then(|p| u32::try_from(p).ok())
        .filter(|p| PERIODS.contains(p));
    if p.is_none() {
        errors.add("period", "The selected period is invalid.");
    }
    p
}

/// An integer `count` between `min` and 10.
fn count(value: Option<&Value>, min: i64, errors: &mut Errors) -> u32 {
    let Some(value) = value else {
        errors.add("count", "The count field is required.");
        return 0;
    };
    match int_of(value).filter(|n| (min..=10).contains(n)) {
        Some(n) => n as u32,
        None => {
            errors.add(
                "count",
                format!("The count field must be between {min} and 10."),
            );
            0
        }
    }
}

// ----- catalog -----

fn matches(offer: &MockOffer, f: &WireFilter) -> bool {
    let has = |key: &str, value: &str| {
        let list = f.list(key);
        list.is_empty() || list.iter().any(|v| v == value)
    };
    let protocols = f.list("protocol");
    has("geo_country", &offer.country)
        && has("geo_region", offer.region())
        && has("geo_city", &offer.city)
        && has("geo_operator", &offer.operator)
        && has("type", offer.r#type.as_str())
        && (protocols.is_empty()
            || offer
                .protocol
                .iter()
                .any(|p| protocols.iter().any(|v| v == p.as_str())))
        && (f.city_rotation != Some(true) || offer.city_rotation())
}

/// Indexes of the in-stock offers matching `f`.
fn in_stock(state: &MockState, f: &WireFilter) -> Vec<usize> {
    (0..state.offers.len())
        .filter(|&i| state.offers[i].stock > 0 && matches(&state.offers[i], f))
        .collect()
}

fn offer_price(offer: &MockOffer, period: u32) -> Option<i64> {
    offer.prices.get(&period).and_then(|p| to_cents(p))
}

/// Minimum price of `period` among `offers`, cents.
fn min_price(state: &MockState, offers: &[usize], period: u32) -> Option<i64> {
    offers
        .iter()
        .filter_map(|&i| offer_price(&state.offers[i], period))
        .min()
}

fn unique<T: PartialEq>(values: impl IntoIterator<Item = T>) -> Vec<T> {
    let mut out = Vec::new();
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

/// The protocol a purchase gets: the first one of the offer the filter allows.
fn pick_protocol(offer: &MockOffer, f: &WireFilter) -> Protocol {
    let allowed = f.list("protocol");
    offer
        .protocol
        .iter()
        .copied()
        .find(|p| allowed.is_empty() || allowed.iter().any(|v| v == p.as_str()))
        .or_else(|| offer.protocol.first().copied())
        .unwrap_or(Protocol::Http)
}

// ----- views -----

fn proxy_view(o: &MockOrder) -> Value {
    json!({
        "id": o.id,
        "login": o.login,
        "password": o.password,
        "protocol": o.protocol,
        "host": o.host,
        "port": o.port,
        "geo_country": o.country,
        "geo_city": o.city,
        "geo_operator": o.operator,
        "private": o.r#type == ProxyType::Private,
        "rotate_ip_url": format!("{SITE}client/v1/rotate?token={}", o.token),
        "rotate_ip_freq": o.rotate_ip_freq,
        "rotate_ip_freq_options": null,
        "city_rotation": o.city_rotation,
        "rotate_city_freq": o.rotate_city_freq,
        "start_at": iso(o.start_at),
        "stop_at": iso(o.stop_at),
    })
}

fn order_view(o: &MockOrder) -> Value {
    // Round half up, as the backend does.
    let fee = MIN_PRICE.max((o.price * FEE_PERCENT + 50) / 100);
    let rotated = o.rotated_by_token_at.max(o.rotated_by_order_at);
    json!({
        "id": o.id,
        "proxy_id": o.proxy_id,
        "user_id": MOCK_USER_ID,
        "login": o.login,
        "password": o.password,
        "protocol": o.protocol,
        "host": o.host,
        "port": o.port,
        "ip_version": "IPv4",
        "private": o.r#type == ProxyType::Private,
        "geo_country": o.country,
        "geo_region": o.region,
        "geo_city": o.city,
        "geo_operator": o.operator,
        "rotate_ip_token": o.token,
        "rotate_ip_freq": o.rotate_ip_freq,
        "ip_rotated_at": rotated.map(iso),
        "city_rotation": o.city_rotation,
        "rotate_city_freq": o.rotate_city_freq,
        "city_rotated_at": o.rotated_city_at.map(iso),
        "credentials_changed_at": null,
        "credentials_change_seen_at": null,
        "fingerprint": o.fingerprint,
        "price": from_cents(o.price),
        "fee": from_cents(fee),
        "income": from_cents(o.price - fee),
        "bonus": null,
        "prolong_period": o.prolong_period,
        "prolong_status": null,
        "prolong_order_id": null,
        "period": o.period,
        "batch_order_id": o.batch_order_id,
        "stop_at": iso(o.stop_at),
        "created_at": iso(o.start_at),
        "updated_at": iso(o.updated_at),
    })
}

fn buyer_order_view(o: &MockOrder) -> Value {
    let mut view = order_view(o);
    if let Value::Object(map) = &mut view {
        map.insert(
            "proxy".into(),
            json!({ "id": o.proxy_id, "hostname": null }),
        );
        map.insert("cashback".into(), Value::Null);
        map.insert("debit_bonus_transaction".into(), Value::Null);
        map.insert("credit_bonus_transaction".into(), Value::Null);
    }
    view
}

/// Runs `f` on order `id` (taken out of the map for the call); 404 for an unknown id.
fn with_order(
    state: &mut MockState,
    id: u64,
    f: impl FnOnce(&mut MockState, &mut MockOrder) -> Reply,
) -> Reply {
    let Some(mut order) = state.orders.remove(&id) else {
        return not_found("Order");
    };
    let reply = f(state, &mut order);
    state.orders.insert(id, order);
    reply
}

// ----- client API -----

fn balance(state: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    ok(json!({ "balance": from_cents(state.balance) }))
}

fn filters(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let offers: Vec<&MockOffer> = in_stock(state, &query_filter(req, None))
        .into_iter()
        .map(|i| &state.offers[i])
        .collect();
    let countries = unique(offers.iter().map(|o| o.country.clone()));
    // The backend de-duplicates with array_unique and keeps the keys: reproduce the object form for > 2
    // countries.
    let geo_country = if countries.len() > 2 {
        Value::Object(
            countries
                .iter()
                .enumerate()
                .map(|(i, c)| ((i * 2).to_string(), json!(c)))
                .collect(),
        )
    } else {
        json!(countries)
    };
    ok(json!({
        "geo_country": geo_country,
        "geo_region": unique(offers.iter().map(|o| o.region().to_string())),
        "geo_city": unique(offers.iter().map(|o| json!({ "geo_city": o.city, "geo_country": o.country }))),
        "geo_operator": unique(offers.iter().map(|o| json!({ "geo_operator": o.operator, "geo_country": o.country }))),
        "type": unique(offers.iter().map(|o| o.r#type)),
        "protocol": unique(offers.iter().flat_map(|o| o.protocol.iter().copied())),
    }))
}

fn tariffs(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let offers = in_stock(state, &query_filter(req, None));
    let items: Vec<Value> = PERIODS
        .into_iter()
        .filter_map(|p| {
            min_price(state, &offers, p).map(|c| json!({ "period": p, "price": from_cents(c) }))
        })
        .collect();
    ok(json!(items))
}

fn order(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let body = body_of(req);
    let mut errors = Errors::default();
    let f = body_filter(&body, &mut errors);
    let p = period(body.get("period"), &mut errors, true);
    let cents = price(body.get("price"), &mut errors);
    let Some(p) = p.filter(|_| errors.is_empty()) else {
        return errors.reply();
    };
    let offers = in_stock(state, &f);
    let min = min_price(state, &offers, p);
    let offer = offers
        .into_iter()
        .find(|&i| offer_price(&state.offers[i], p) == min);
    let Some(offer) = offer.filter(|_| min == Some(cents)) else {
        return fail(400, "No proxies available to order");
    };
    if state.balance < cents {
        return fail(400, "Low Balance");
    }
    let protocol = pick_protocol(&state.offers[offer], &f);
    let bought = state.buy(offer, p, cents, protocol, None);
    created(201, proxy_view(&bought))
}

fn proxies(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let expired = req.query_one("expired");
    if expired.is_some_and(|e| e != "0" && e != "1") {
        return invalid("expired", "The selected expired is invalid.");
    }
    let want_expired = expired == Some("1");
    let list: Vec<Value> = state
        .orders
        .values()
        .filter(|o| state.active(o) != want_expired)
        .map(proxy_view)
        .collect();
    ok(json!(list))
}

fn proxy(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |_, o| ok(proxy_view(o)))
}

/// Validates `rotate_ip_freq` / `rotate_city_freq` of a body.
fn update_freqs(o: &MockOrder, body: &Map<String, Value>, errors: &mut Errors) {
    if let Some(freq) = body.get("rotate_ip_freq") {
        match freq.as_i64().filter(|_| freq.is_i64() || freq.is_u64()) {
            None => errors.add(
                "rotate_ip_freq",
                "The rotate ip freq field must be an integer.",
            ),
            Some(f) if f > 60 => errors.add(
                "rotate_ip_freq",
                "The rotate ip freq must not be greater than 60.",
            ),
            Some(f) if f < 0 => {
                errors.add("rotate_ip_freq", "The rotate ip freq must be at least 0.")
            }
            Some(_) => {}
        }
    }
    if let Some(freq) = body.get("rotate_city_freq") {
        match int_of(freq).filter(|f| CITY_FREQS.contains(f)) {
            None => errors.add(
                "rotate_city_freq",
                "The selected rotate city freq is invalid.",
            ),
            Some(f) if f != 0 && !o.city_rotation => errors.add(
                "rotate_city_freq",
                "Proxy does not support server rotation within the city.",
            ),
            Some(_) => {}
        }
    }
}

fn apply_freqs(now: i64, o: &mut MockOrder, body: &Map<String, Value>) {
    if let Some(f) = body.get("rotate_ip_freq").and_then(int_of) {
        o.rotate_ip_freq = f as u32;
    }
    if let Some(f) = body.get("rotate_city_freq").and_then(int_of) {
        o.rotate_city_freq = f as u32;
    }
    o.updated_at = now;
}

fn update_proxy(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let body = body_of(req);
    with_order(state, id, |state, o| {
        let mut errors = Errors::default();
        update_freqs(o, &body, &mut errors);
        if !errors.is_empty() {
            return errors.reply();
        }
        if !state.active(o) {
            return fail(400, "Proxy expired.");
        }
        apply_freqs(state.now, o, &body);
        ok(proxy_view(o))
    })
}

fn rotate_city(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |state, o| {
        if !o.city_rotation {
            return fail(
                400,
                "Proxy does not support server rotation within the city.",
            );
        }
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        if let Some(wait) = cooldown(state.now, o.rotated_city_at, 180) {
            return wait;
        }
        o.rotated_city_at = Some(state.now);
        created(
            202,
            json!({ "message": "Proxy server within the city will be changed soon." }),
        )
    })
}

fn fingerprint_profiles(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |_, o| {
        if o.r#type != ProxyType::Private {
            return fail(400, "Provider doesn't support fingerprint.");
        }
        ok(json!({ "profiles": FINGERPRINTS, "current": o.fingerprint }))
    })
}

fn set_fingerprint(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let body = body_of(req);
    with_order(state, id, |state, o| {
        let Some(value) = body.get("fingerprint") else {
            return invalid("fingerprint", "The fingerprint field must be present.");
        };
        if o.r#type != ProxyType::Private {
            return if value.is_null() {
                fail(400, "Provider doesn't support fingerprint.")
            } else {
                invalid("fingerprint", "Provider doesn't support fingerprint.")
            };
        }
        let value = match value {
            Value::Null => None,
            Value::String(s) if FINGERPRINTS.contains(&s.as_str()) => Some(s.clone()),
            _ => return invalid("fingerprint", "Invalid fingerprint value."),
        };
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        o.fingerprint = value;
        o.updated_at = state.now;
        Reply {
            status: 204,
            json: None,
            text: None,
            headers: Vec::new(),
        }
    })
}

fn rotate_by_token(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let body = body_of(req);
    let token = body
        .get("token")
        .cloned()
        .or_else(|| query_value(req, "token"));
    if is_blank(token.as_ref()) {
        return invalid("token", "The token field is required.");
    }
    let Some(Value::String(token)) = token else {
        return invalid("token", "The token field must be a string.");
    };
    if token.chars().count() != 64 {
        return invalid("token", "The token field must be 64 characters.");
    }
    let id = state
        .orders
        .values()
        .find(|o| o.token == token && state.active(o))
        .map(|o| o.id);
    let Some(id) = id else {
        return fail(400, "Proxy expired or doesn't exist.");
    };
    with_order(state, id, |state, o| {
        if let Some(wait) = cooldown(state.now, o.rotated_by_token_at, 120) {
            return wait;
        }
        o.rotated_by_token_at = Some(state.now);
        created(
            202,
            json!({ "message": "Proxy IP-address will be rotated soon." }),
        )
    })
}

// ----- sale -----

fn catalog(state: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    let countries = unique(state.offers.iter().map(|o| o.country.clone()));
    let types = [ProxyType::Shared, ProxyType::Private];
    let price_of = |country: &str, r#type: ProxyType, periods: &[u32]| -> Value {
        let offers: Vec<usize> = (0..state.offers.len())
            .filter(|&i| {
                let o = &state.offers[i];
                o.country == country && o.r#type == r#type && o.stock > 0
            })
            .collect();
        periods
            .iter()
            .filter_map(|&p| min_price(state, &offers, p))
            .min()
            .map_or(Value::Null, |c| json!(from_cents(c)))
    };
    let items: Vec<Value> = countries
        .iter()
        .map(|country| {
            let types_of = |periods: &[u32]| -> Vec<Value> {
                types
                    .iter()
                    .map(|&t| json!({ "type": t, "price": price_of(country, t, periods) }))
                    .collect()
            };
            let periods: Vec<Value> = [1, 7, 30]
                .iter()
                .map(|&p| json!({ "period": p, "types": types_of(&[p]) }))
                .collect();
            json!({ "country": country, "types": types_of(&[1, 7, 30]), "periods": periods })
        })
        .collect();
    ok(json!(items))
}

fn countries(state: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    let mut countries = unique(state.offers.iter().map(|o| o.country.clone()));
    countries.sort();
    ok(json!({ "data": countries }))
}

/// Parses an optional query boolean (`1`/`0`/`true`/…); adds an error for anything else.
fn query_bool(req: &MockRequest, key: &str, errors: &mut Errors, message: &str) -> Option<bool> {
    let value = req.query_one(key)?;
    if BOOL_TRUE.contains(&value) {
        Some(true)
    } else if BOOL_FALSE.contains(&value) {
        Some(false)
    } else {
        errors.add(key, message);
        None
    }
}

fn pools(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let mut errors = Errors::default();
    let p = period(query_value(req, "period").as_ref(), &mut errors, false);
    let rotation = query_bool(
        req,
        "city_rotation",
        &mut errors,
        "The city rotation field must be true or false.",
    );
    if !errors.is_empty() {
        return errors.reply();
    }
    let mut f = query_filter(req, None);
    f.city_rotation = rotation;
    let periods = p.map_or(PERIODS.to_vec(), |p| vec![p]);
    let offers = in_stock(state, &f);
    // (period, country, type, cents) → count, in insertion order.
    let mut items: Vec<(u32, String, ProxyType, i64, u32)> = Vec::new();
    for per in periods {
        for &i in &offers {
            let o = &state.offers[i];
            let Some(cents) = offer_price(o, per) else {
                continue;
            };
            match items
                .iter_mut()
                .find(|it| it.0 == per && it.1 == o.country && it.2 == o.r#type && it.3 == cents)
            {
                Some(item) => item.4 += o.stock,
                None => items.push((per, o.country.clone(), o.r#type, cents, o.stock)),
            }
        }
    }
    let data: Vec<Value> = items
        .into_iter()
        .map(|(per, country, t, cents, n)| {
            json!({
                "filters": { "geo_country": country, "type": t },
                "count": n,
                "price": from_cents(cents),
                "period": per,
            })
        })
        .collect();
    ok(json!({ "data": data }))
}

/// In-stock offers of the pool with exactly `cents` for `p`, and their total stock.
fn pool(state: &MockState, f: &WireFilter, p: u32, cents: i64) -> (Vec<usize>, u32) {
    let offers: Vec<usize> = in_stock(state, f)
        .into_iter()
        .filter(|&i| offer_price(&state.offers[i], p) == Some(cents))
        .collect();
    let stock = offers.iter().map(|&i| state.offers[i].stock).sum();
    (offers, stock)
}

fn offer(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let mut errors = Errors::default();
    let r#type = req.query_one("filters[type]").unwrap_or("");
    if r#type.is_empty() {
        errors.add("filters.type", "The filters.type field is required.");
    } else if r#type != "private" && r#type != "shared" {
        errors.add("filters.type", "The selected filters.type is invalid.");
    }
    let p = period(query_value(req, "period").as_ref(), &mut errors, true);
    let cents = price(query_value(req, "price").as_ref(), &mut errors);
    let n = count(query_value(req, "count").as_ref(), 1, &mut errors);
    let Some(p) = p.filter(|_| errors.is_empty()) else {
        return errors.reply();
    };
    let mut f = query_filter(req, Some("filters"));
    f.lists.insert("type", vec![r#type.to_string()]);
    f.city_rotation = req
        .query_one("filters[city_rotation]")
        .map(|v| BOOL_TRUE.contains(&v));
    let (offers, stock) = pool(state, &f, p, cents);
    if stock < n {
        return fail(400, "No proxies available to order");
    }
    let private = r#type == "private";
    ok(json!({
        "geo_city": unique(offers.iter().map(|&i| state.offers[i].city.clone())),
        "geo_operator": unique(offers.iter().map(|&i| state.offers[i].operator.clone())),
        "rotate": if private { json!({ "configurable": true, "freq": null }) } else { json!({ "configurable": false, "freq": [5, 10, 15] }) },
        "network": ["4g"],
        "vpn": false,
        "fingerprint_supported": private,
    }))
}

/// Body of `sale/order` and `deferred-orders`: filters, period, price, showcase ids.
fn sale_body(req: &MockRequest) -> (WireFilter, Option<u32>, i64, Errors) {
    let body = body_of(req);
    let mut errors = Errors::default();
    let f = body_filter(&body, &mut errors);
    let p = period(body.get("period"), &mut errors, true);
    let cents = price(body.get("price"), &mut errors);
    let has_proxy = !is_blank(body.get("proxy_id"));
    let has_shop = !is_blank(body.get("referrer_shop_id"));
    if has_proxy && !has_shop {
        errors.add(
            "referrer_shop_id",
            "The referrer shop id field is required when proxy id is present.",
        );
    }
    if has_shop && !has_proxy {
        errors.add(
            "proxy_id",
            "The proxy id field is required when referrer shop id is present.",
        );
    }
    // Showcases are not modelled: no proxy belongs to a seller.
    if has_proxy && has_shop {
        errors.add("proxy_id", "The proxy_id is invalid.");
    }
    (f, p, cents, errors)
}

fn sale_order(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let (f, p, cents, errors) = sale_body(req);
    let Some(p) = p.filter(|_| errors.is_empty()) else {
        return errors.reply();
    };
    let (offers, _) = pool(state, &f, p, cents);
    let Some(&first) = offers.first().filter(|_| cents >= MIN_PRICE) else {
        return fail(400, "No proxies available to order");
    };
    if state.balance < cents {
        return fail(400, "Insufficient funds.");
    }
    let protocol = pick_protocol(&state.offers[first], &f);
    let bought = state.buy(first, p, cents, protocol, None);
    created(201, json!({ "data": order_view(&bought) }))
}

fn batch_order(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let body = body_of(req);
    let mut errors = Errors::default();
    let f = body_filter(&body, &mut errors);
    let p = period(body.get("period"), &mut errors, true);
    let cents = price(body.get("price"), &mut errors);
    let n = count(body.get("count"), 2, &mut errors);
    let Some(p) = p.filter(|_| errors.is_empty()) else {
        return errors.reply();
    };
    let (offers, stock) = pool(state, &f, p, cents);
    if stock < n || cents < MIN_PRICE {
        return fail(400, "No proxies available to order");
    }
    if state.balance < cents * i64::from(n) {
        return fail(400, "Insufficient funds.");
    }
    // The real job runs in the background; the mock buys all `count` at once (all or nothing).
    let id = state.next_id();
    for _ in 0..n {
        let Some(&i) = offers.iter().find(|&&i| state.offers[i].stock > 0) else {
            break;
        };
        let protocol = pick_protocol(&state.offers[i], &f);
        state.buy(i, p, cents, protocol, Some(id));
    }
    created(
        201,
        json!({ "data": {
            "id": id,
            "user_id": MOCK_USER_ID,
            "filters": f.stored(),
            "period": p,
            "price": from_cents(cents),
            "count": n,
            "status": "new",
            "created_at": iso(state.now),
            "updated_at": iso(state.now),
        } }),
    )
}

fn valid_email(email: &str) -> bool {
    match email.split_once('@') {
        Some((user, host)) => {
            !user.is_empty()
                && !host.is_empty()
                && !host.contains('@')
                && !email.chars().any(char::is_whitespace)
        }
        None => false,
    }
}

fn subscription_view(s: &SubscriptionRecord) -> Value {
    json!({
        "id": s.id,
        "user_id": MOCK_USER_ID,
        "email": s.email,
        "filters": s.filters,
        "period": s.period,
        "check_at": null,
        "satisfied_at": null,
        "created_at": iso(s.at),
        "updated_at": iso(s.at),
    })
}

fn subscribe(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let body = body_of(req);
    let mut errors = Errors::default();
    let f = body_filter(&body, &mut errors);
    let p = period(body.get("period"), &mut errors, false);
    let email = body.get("email");
    if is_blank(email) {
        errors.add("email", "The email field is required.");
    } else if !email.and_then(Value::as_str).is_some_and(valid_email) {
        errors.add("email", "The email field must be a valid email address.");
    }
    if !errors.is_empty() {
        return errors.reply();
    }
    let email = email.and_then(Value::as_str).unwrap_or_default();
    let stocked = in_stock(state, &f).into_iter().any(|i| match p {
        None => !state.offers[i].prices.is_empty(),
        Some(p) => offer_price(&state.offers[i], p).is_some(),
    });
    if stocked {
        return fail(400, "Proxy in stock");
    }
    let filters = f.stored();
    if let Some(same) = state
        .subscriptions
        .iter()
        .find(|s| s.email == email && s.period == p && s.filters == filters)
    {
        return ok(json!({ "data": subscription_view(same) }));
    }
    if state.subscriptions.len() >= MAX_SUBSCRIPTIONS {
        return fail(429, "The limit of 25 active subscriptions has been reached");
    }
    let sub = SubscriptionRecord {
        id: state.next_id(),
        email: email.to_string(),
        filters,
        period: p,
        at: state.now,
    };
    let view = subscription_view(&sub);
    state.subscriptions.push(sub);
    created(201, json!({ "data": view }))
}

fn deferred_view(d: &Deferred) -> Value {
    json!({
        "id": d.id,
        "user_id": MOCK_USER_ID,
        "payment_order_id": null,
        "shop_user_id": null,
        "proxy_id": null,
        "filters": d.filters,
        "period": d.period,
        "price": from_cents(d.price),
        "test_allow_real": false,
        // Nothing links it to a top-up in the mock, so it stays `new`.
        "status": "new",
        "order_id": null,
        "created_at": iso(d.at),
        "updated_at": iso(d.at),
    })
}

fn deferred_orders(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let status = req.query_one("status");
    let recent = req.query_one("recent");
    let mut errors = Errors::default();
    if status.is_some_and(|s| !DEFERRED_STATUSES.contains(&s)) {
        errors.add("status", "The selected status is invalid.");
    }
    if recent.is_some_and(|r| r != "0" && r != "1") {
        errors.add("recent", "The recent field must be true or false.");
    }
    if !errors.is_empty() {
        return errors.reply();
    }
    let list: Vec<Value> = state
        .deferred
        .iter()
        .filter(|_| status.is_none_or(|s| s == "new"))
        .filter(|d| recent != Some("1") || state.now - d.at <= 30 * 60)
        .map(deferred_view)
        .collect();
    ok(json!({ "data": list }))
}

fn create_deferred_order(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let (f, p, cents, errors) = sale_body(req);
    let Some(p) = p.filter(|_| errors.is_empty()) else {
        return errors.reply();
    };
    if pool(state, &f, p, cents).0.is_empty() {
        return fail(400, "No proxies available to order");
    }
    let d = Deferred {
        id: state.next_id(),
        filters: f.stored(),
        period: p,
        price: cents,
        at: state.now,
    };
    let view = deferred_view(&d);
    state.deferred.push(d);
    created(201, json!({ "data": view }))
}

// ----- orders -----

fn list_orders(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let mut errors = Errors::default();
    let mut bounds = [None, None];
    for (bound, key) in bounds.iter_mut().zip(["from", "to"]) {
        if let Some(v) = req.query_one(key) {
            *bound = parse_time(v);
            if bound.is_none() {
                errors.add(key, format!("The {key} field must be a valid date."));
            }
        }
    }
    if !errors.is_empty() {
        return errors.reply();
    }
    let page = req
        .query_one("page")
        .and_then(|p| p.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let [from, to] = bounds;
    let all: Vec<&MockOrder> = state
        .orders
        .values()
        .rev()
        .filter(|o| from.is_none_or(|f| o.start_at >= f) && to.is_none_or(|t| o.start_at <= t))
        .collect();
    let total = all.len();
    let last_page = total.div_ceil(PER_PAGE).max(1);
    let data: Vec<Value> = all
        .iter()
        .skip((page - 1) * PER_PAGE)
        .take(PER_PAGE)
        .map(|o| buyer_order_view(o))
        .collect();
    let path = format!("{SITE}v1/orders/buyer");
    let url = |n: usize| format!("{path}?page={n}");
    let prev = (page > 1).then(|| page - 1);
    let next = (page < last_page).then(|| page + 1);
    let mut links = vec![json!({
        "url": prev.map(url), "label": "&laquo; Previous", "page": prev, "active": false,
    })];
    links.extend(
        (1..=last_page).map(
            |n| json!({ "url": url(n), "label": n.to_string(), "page": n, "active": n == page }),
        ),
    );
    links.push(json!({
        "url": next.map(url), "label": "Next &raquo;", "page": next, "active": false,
    }));
    let from_item = (page - 1) * PER_PAGE + 1;
    let count = data.len();
    ok(json!({
        "data": data,
        "links": { "first": url(1), "last": url(last_page), "prev": prev.map(url), "next": next.map(url) },
        "meta": {
            "current_page": page,
            "from": (count > 0).then_some(from_item),
            "last_page": last_page,
            "links": links,
            "path": path,
            "per_page": PER_PAGE,
            "to": (count > 0).then_some(from_item + count - 1),
            "total": total,
        },
    }))
}

fn update_order(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let body = body_of(req);
    with_order(state, id, |state, o| {
        let mut errors = Errors::default();
        update_freqs(o, &body, &mut errors);
        let prolong = body.get("prolong_period");
        let prolong_value = match prolong {
            None | Some(Value::Null) => None,
            Some(v) => {
                let p = int_of(v)
                    .and_then(|p| u32::try_from(p).ok())
                    .filter(|p| o.periods.contains(p));
                if p.is_none() {
                    errors.add(
                        "prolong_period",
                        "The selected renewal period is not available.",
                    );
                }
                p
            }
        };
        if !errors.is_empty() {
            return errors.reply();
        }
        if !state.active(o) {
            return fail(400, "Proxy expired.");
        }
        apply_freqs(state.now, o, &body);
        if prolong.is_some() {
            o.prolong_period = prolong_value;
        }
        ok(json!({ "data": order_view(o) }))
    })
}

fn rotate_order(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |state, o| {
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        if let Some(wait) = cooldown(state.now, o.rotated_by_order_at, 60) {
            return wait;
        }
        o.rotated_by_order_at = Some(state.now);
        created(202, json!({ "rotate_ip_available_in": 60 }))
    })
}

fn credentials(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |state, o| {
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        ok(json!({ "data": {
            "protocol": o.protocol, "host": o.host, "port": o.port, "login": o.login, "password": o.password,
        } }))
    })
}

fn external_ip(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |state, o| {
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        ok(json!({ "ip": format!("192.0.2.{}", o.id % 256) }))
    })
}

fn vpn_config(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    with_order(state, id, |state, o| {
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        Reply {
            status: 200,
            json: None,
            text: Some(format!(
                "client\ndev tun\nproto udp\nremote {} 1194\nauth-user-pass\n",
                o.host
            )),
            headers: vec![
                ("Content-Type".into(), "text/plain; charset=UTF-8".into()),
                (
                    "Content-Disposition".into(),
                    "attachment; filename=\"config.ovpn\"".into(),
                ),
            ],
        }
    })
}

fn change_protocol(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let to = body_of(req).get("protocol").cloned();
    with_order(state, id, |state, o| {
        let to = match to {
            None | Some(Value::Null) => {
                return invalid("protocol", "The protocol field is required.");
            }
            Some(v) => serde_json::from_value::<Protocol>(v).ok(),
        };
        let Some(to) = to.filter(|p| *p != o.protocol) else {
            return invalid("protocol", "The selected protocol is invalid.");
        };
        if !state.active(o) || !o.protocols.contains(&to) || o.protocol_changes >= 2 {
            return fail(400, "Protocol change is not available.");
        }
        let changes = json!({
            "protocol": { "from": o.protocol, "to": to },
            "port": { "from": o.port, "to": o.port + 10_000 },
        });
        o.protocol = to;
        o.port += 10_000;
        o.protocol_changes += 1;
        o.updated_at = state.now;
        let change_id = state.next_id();
        let at = iso(state.now);
        created(
            201,
            json!({ "data": {
                "id": change_id, "order_id": o.id, "changes": changes, "created_at": at, "updated_at": at,
            } }),
        )
    })
}

fn recovery_view(r: &Recovery) -> Value {
    json!({
        "id": r.id,
        "order_id": r.order_id,
        "replace_allowed": r.replace_allowed,
        "state": "postcheck",
        "precheck": false,
        "reboot": "success",
        "postcheck": true,
        "replace": null,
        "replace_changes": null,
        // The mock recovers at once: the reboot helps.
        "status": "success",
        "ticket_id": null,
        "available_in": 0,
        "created_at": iso(r.at),
        "updated_at": iso(r.at),
    })
}

fn recover(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let allowed = body_of(req).get("replace_allowed").cloned();
    with_order(state, id, |state, o| {
        let allowed = match allowed {
            None | Some(Value::Null) => {
                return invalid("replace_allowed", "The replace allowed field is required.");
            }
            Some(Value::Bool(b)) => b,
            Some(_) => {
                return invalid(
                    "replace_allowed",
                    "The replace allowed field must be true or false.",
                );
            }
        };
        if o.r#type != ProxyType::Private {
            return fail(400, "Recovery is not supported.");
        }
        if !state.active(o) {
            return fail(400, "Order is not on sale");
        }
        let r = Recovery {
            id: state.next_id(),
            order_id: o.id,
            replace_allowed: allowed,
            at: state.now,
        };
        let view = recovery_view(&r);
        state.recoveries.insert(r.id, r);
        created(201, json!({ "data": view }))
    })
}

fn recovery(state: &mut MockState, _: &MockRequest, id: u64) -> Reply {
    match state.recoveries.get(&id) {
        Some(r) => ok(json!({ "data": recovery_view(r) })),
        None => not_found("ProxyRecovery"),
    }
}

fn feedback(state: &mut MockState, req: &MockRequest, id: u64) -> Reply {
    let body = body_of(req);
    with_order(state, id, |state, o| {
        let mut errors = Errors::default();
        let rating = match body.get("rating") {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(v) if *v == json!(1) || *v == json!("1") => Some(true),
            Some(v) if *v == json!(0) || *v == json!("0") => Some(false),
            Some(_) => {
                errors.add("rating", "The rating field must be true or false.");
                None
            }
        };
        let review = match body.get("review") {
            None => None,
            Some(Value::String(s)) if (4..=255).contains(&s.chars().count()) => Some(s.clone()),
            Some(_) => {
                errors.add(
                    "review",
                    "The review field must be between 4 and 255 characters.",
                );
                None
            }
        };
        if !errors.is_empty() {
            return errors.reply();
        }
        let now = state.now;
        let existing = state.feedback.contains_key(&o.id);
        if !existing {
            let fb = FeedbackRecord {
                id: state.next_id(),
                rating: None,
                review: None,
                created_at: now,
                updated_at: now,
            };
            state.feedback.insert(o.id, fb);
        }
        let fb = state
            .feedback
            .get_mut(&o.id)
            .expect("feedback inserted above");
        if rating.is_some() {
            fb.rating = rating;
        }
        if review.is_some() {
            fb.review = review;
        }
        fb.updated_at = now;
        created(
            if existing { 200 } else { 201 },
            json!({ "data": {
                "id": fb.id, "order_id": o.id, "rating": fb.rating, "review": fb.review,
                "created_at": iso(fb.created_at), "updated_at": iso(fb.updated_at),
            } }),
        )
    })
}

// ----- account -----

fn payment(state: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    let spent: i64 = state.orders.values().map(|o| o.price).sum();
    ok(json!({ "data": {
        "payment": {
            "id": MOCK_USER_ID,
            "id_user": MOCK_USER_ID,
            "spent": spent as f64 / 100.0,
            "income_usd": 0,
            "income_now": 0,
            "created_at": iso(state.now),
            "updated_at": iso(state.now),
            "balance": state.balance as f64 / 100.0,
        },
        "bonus": null,
    } }))
}

fn check_balance(state: &mut MockState, req: &MockRequest, _: u64) -> Reply {
    let mut errors = Errors::default();
    let cents = price(query_value(req, "price").as_ref(), &mut errors);
    let n = count(query_value(req, "count").as_ref(), 1, &mut errors);
    if !errors.is_empty() {
        return errors.reply();
    }
    let total = cents * i64::from(n);
    let enough = state.balance >= total;
    let available = state.balance.max(0);
    let usage = if enough { total } else { available };
    ok(json!({ "data": {
        "enough": enough,
        "lack": from_cents(if enough { 0 } else { total - available }),
        "bonus_usage": "0.00",
        "bonus_left": "0.00",
        "bonus_credit": "0.00",
        "balance_usage": from_cents(usage),
        "balance_left": from_cents(state.balance - usage),
    } }))
}

fn periods(_: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    ok(json!({ "data": PERIODS }))
}

fn fee(_: &mut MockState, _: &MockRequest, _: u64) -> Reply {
    ok(json!({ "data": { "percent": FEE_PERCENT, "min": from_cents(MIN_PRICE) } }))
}

// ----- routing -----

const GET: &[Method] = &[Method::Get];
const POST: &[Method] = &[Method::Post];
const PUT: &[Method] = &[Method::Put];

macro_rules! route {
    ($methods:expr, $pattern:literal, $handler:expr) => {
        route!($methods, $pattern, $handler, false)
    };
    ($methods:expr, $pattern:literal, $handler:expr, $public:literal) => {
        Route {
            methods: $methods,
            pattern: $pattern,
            handler: $handler,
            public: $public,
        }
    };
}

pub(super) const ROUTES: &[Route] = &[
    // Client API
    route!(GET, "client/v1/balance", balance),
    route!(GET, "client/v1/filters", filters),
    route!(GET, "client/v1/tariffs", tariffs),
    route!(POST, "client/v1/order", order),
    route!(GET, "client/v1/proxies", proxies),
    route!(GET, "client/v1/proxies/{id}", proxy),
    route!(PUT, "client/v1/proxies/{id}", update_proxy),
    route!(POST, "client/v1/proxies/{id}/rotate-city", rotate_city),
    route!(
        GET,
        "client/v1/proxies/{id}/fingerprint-profiles",
        fingerprint_profiles
    ),
    route!(PUT, "client/v1/proxies/{id}/fingerprint", set_fingerprint),
    route!(
        &[Method::Get, Method::Post, Method::Put],
        "client/v1/rotate",
        rotate_by_token,
        true
    ),
    // api/v1: sale
    route!(GET, "v1/sale/catalog", catalog, true),
    route!(GET, "v1/sale/countries", countries, true),
    route!(GET, "v1/sale/pools", pools),
    route!(GET, "v1/sale/offer", offer),
    route!(POST, "v1/sale/order", sale_order),
    route!(POST, "v1/sale/batchOrder", batch_order),
    route!(POST, "v1/sale/order/subscriptions", subscribe),
    route!(GET, "v1/deferred-orders", deferred_orders),
    route!(POST, "v1/deferred-orders", create_deferred_order),
    // api/v1: orders
    route!(GET, "v1/orders/buyer", list_orders),
    route!(PUT, "v1/orders/{id}", update_order),
    route!(POST, "v1/orders/{id}/rotate", rotate_order),
    route!(GET, "v1/orders/{id}/credentials", credentials),
    route!(GET, "v1/orders/{id}/external-ip", external_ip),
    route!(GET, "v1/orders/{id}/vpn-config", vpn_config),
    route!(POST, "v1/orders/{id}/protocol-change", change_protocol),
    route!(POST, "v1/orders/{id}/recover", recover),
    route!(GET, "v1/proxy-recoveries/{id}", recovery),
    route!(POST, "v1/orders/{id}/feedback", feedback),
    // api/v1: account
    route!(GET, "v1/user/payment", payment),
    route!(GET, "v1/user/payment/check-balance", check_balance),
    route!(GET, "v1/config/periods", periods),
    route!(GET, "v1/config/fee", fee),
];

/// Default body of a status queued by `fail_next` without a body.
pub(super) fn default_body(status: u16) -> Value {
    let message = match status {
        422 => return json!({ "message": "The given data was invalid.", "errors": {} }),
        200..=299 => return json!({}),
        400 => "Bad Request",
        401 => "Unauthenticated.",
        403 => "This action is unauthorized.",
        404 => "Order not found.",
        429 => "Too Many Attempts.",
        456 => "Banned",
        500 => "Server Error",
        _ => "Error",
    };
    json!({ "message": message })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn route_patterns() {
        let r = route!(GET, "v1/orders/{id}/rotate", periods);
        assert_eq!(r.matches("v1/orders/12/rotate"), Some(12));
        assert_eq!(r.matches("v1/orders/x/rotate"), None);
        assert_eq!(r.matches("v1/orders/12"), None);
        assert_eq!(r.matches("v1/orders/12/rotate/x"), None);
        assert_eq!(
            route!(GET, "v1/config/fee", fee).matches("v1/config/fee"),
            Some(0)
        );
    }

    #[test]
    fn laravel_422_message() {
        let mut errors = Errors::default();
        errors.add("period", "A.");
        errors.add("price", "B.");
        errors.add("price", "C.");
        let reply = errors.reply();
        assert_eq!(reply.status, 422);
        assert_eq!(
            reply.json.unwrap(),
            json!({ "message": "A. (and 2 more errors)", "errors": { "period": ["A."], "price": ["B.", "C."] } })
        );
    }
}
