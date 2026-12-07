//! Client API (`client/v1`): `client.client()`.

use serde_json::{Value, json};

use crate::types::{
    AvailableFilters, Balance, FingerprintProfiles, OrderProxyParams, Proxy, ProxyFilter, Tariff,
    UpdateProxyParams,
};
use crate::wire::{Call, Request, body_filters, object};

/// Client API: balance, filters, tariffs, buying one proxy, managing proxies, rotation. Get it with
/// `client.client()`.
#[derive(Debug, Clone, Copy)]
pub struct ClientApi<'a, C>(pub(crate) &'a C);

section_methods!(ClientApi {
    /// Account balance in USD.
    fn balance() -> Balance;

    /// Filter values of proxies available for purchase under `filter`. Lists are normalized to `Vec`s.
    fn filters(filter: &ProxyFilter) -> AvailableFilters;

    /// Periods available under `filter` with their current minimum price. Empty when nothing is available.
    fn tariffs(filter: &ProxyFilter) -> Vec<Tariff>;

    /// Buys one proxy and charges the balance. `price` must equal the current tariff price for `period`
    /// and the same filters. Not idempotent. HTTP 400 (`ApiErrorKind::Other`) when nothing matches, the
    /// price differs, or the balance is low.
    fn order(params: &OrderProxyParams) -> Proxy;

    /// Your active proxies, or with `Some(true)` the finished ones. No pagination, no guaranteed order.
    fn proxies(expired: Option<bool>) -> Vec<Proxy>;

    /// One proxy, in any state.
    fn proxy(id: u64) -> Proxy;

    /// Changes the automatic IP / city rotation frequency; `0` disables it. Returns the updated proxy.
    fn update_proxy(id: u64, params: &UpdateProxyParams) -> Proxy;

    /// Queues a change of the proxy server within the city (once per 180 s per proxy).
    fn rotate_city(id: u64) -> ();

    /// TCP-fingerprint profiles of a private proxy and the current one.
    fn fingerprint_profiles(id: u64) -> FingerprintProfiles;

    /// Sets the TCP-fingerprint profile (one of `fingerprint_profiles().profiles`), or resets it with
    /// `None`.
    fn set_fingerprint(id: u64, value: Option<&str>) -> ();

    /// Queues an IP rotation by the proxy's rotation token, once per 120 s per proxy. Pass the `token` of
    /// `rotate_ip_url` or the whole `rotate_ip_url`. Sends no bearer token.
    fn rotate(token_or_url: &str) -> ();
});

fn balance() -> Call<Balance> {
    Call::json(Request::get("client/v1/balance"))
}

fn filters(filter: &ProxyFilter) -> Call<AvailableFilters> {
    Call::json(Request::get("client/v1/filters").filter(None, filter))
}

fn tariffs(filter: &ProxyFilter) -> Call<Vec<Tariff>> {
    Call::json(Request::get("client/v1/tariffs").filter(None, filter))
}

fn order(params: &OrderProxyParams) -> Call<Proxy> {
    let body = object(vec![
        ("filters", body_filters(&params.filters)),
        ("period", Some(json!(params.period))),
        ("price", Some(json!(params.price))),
    ]);
    Call::json(Request::post("client/v1/order", Some(body)))
}

fn proxies(expired: Option<bool>) -> Call<Vec<Proxy>> {
    Call::json(Request::get("client/v1/proxies").flag("expired", expired))
}

fn proxy(id: u64) -> Call<Proxy> {
    Call::json(Request::get(format!("client/v1/proxies/{id}")))
}

fn update_proxy(id: u64, params: &UpdateProxyParams) -> Call<Proxy> {
    let body = object(vec![
        ("rotate_ip_freq", params.rotate_ip_freq.map(Value::from)),
        ("rotate_city_freq", params.rotate_city_freq.map(Value::from)),
    ]);
    Call::json(Request::put(format!("client/v1/proxies/{id}"), body))
}

fn rotate_city(id: u64) -> Call<()> {
    Call::unit(Request::post(
        format!("client/v1/proxies/{id}/rotate-city"),
        None,
    ))
}

fn fingerprint_profiles(id: u64) -> Call<FingerprintProfiles> {
    Call::json(Request::get(format!(
        "client/v1/proxies/{id}/fingerprint-profiles"
    )))
}

fn set_fingerprint(id: u64, value: Option<&str>) -> Call<()> {
    Call::unit(Request::put(
        format!("client/v1/proxies/{id}/fingerprint"),
        json!({ "fingerprint": value }),
    ))
}

fn rotate(token_or_url: &str) -> Call<()> {
    let token = token_from(token_or_url);
    Call::unit(
        Request::get("client/v1/rotate")
            .arg("token", token)
            .anonymous(),
    )
}

/// The `token` query parameter of a `rotate_ip_url`, or the argument itself when it is not a URL.
fn token_from(token_or_url: &str) -> String {
    let lower = token_or_url.get(..8).unwrap_or("").to_ascii_lowercase();
    if !(lower.starts_with("http://") || lower.starts_with("https://")) {
        return token_or_url.to_string();
    }
    reqwest::Url::parse(token_or_url)
        .ok()
        .and_then(|url| {
            url.query_pairs()
                .find(|(k, _)| k == "token")
                .map(|(_, v)| v.into_owned())
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::token_from;

    #[test]
    fn token_from_url_or_token() {
        assert_eq!(token_from("abc"), "abc");
        assert_eq!(
            token_from("https://onlineproxy.io/api/client/v1/rotate?token=xyz"),
            "xyz"
        );
        assert_eq!(token_from("HTTP://h/rotate?a=1&token=t"), "t");
        assert_eq!(token_from("https://h/rotate"), "");
    }
}
