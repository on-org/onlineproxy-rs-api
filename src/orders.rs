//! Bought orders (`v1/orders`, `v1/proxy-recoveries`): `client.orders()`.

use serde_json::{Value, json};

use crate::error::Result;
use crate::transport::HttpResponse;
use crate::types::{
    BuyerOrder, Credentials, ExternalIp, Feedback, FeedbackParams, Order, OrderRotation,
    OrdersListParams, Page, Protocol, ProtocolChange, ProxyRecovery, UpdateOrderParams, VpnConfig,
};
use crate::wire::{Call, Request, api_error, object, parse_json};

/// Bought orders. Get it with `client.orders()`.
#[derive(Debug, Clone, Copy)]
pub struct Orders<'a, C>(pub(crate) &'a C);

section_methods!(Orders {
    /// Your orders, newest first, 15 per page. `from`/`to` filter by creation time (inclusive). The
    /// paginator is returned whole (`data`, `links`, `meta`).
    fn list(params: &OrdersListParams) -> Page<BuyerOrder>;

    /// Changes rotation intervals and auto-renewal; `None` fields keep their values.
    fn update(id: u64, params: &UpdateOrderParams) -> Order;

    /// Queues an IP rotation (once per 60 s per order). Returns the seconds until the next one is allowed.
    fn rotate(id: u64) -> OrderRotation;

    /// Current connection settings of an active order (10 requests per minute per user).
    fn credentials(id: u64) -> Credentials;

    /// The IP address seen through the proxy (can take ~10 s).
    fn external_ip(id: u64) -> ExternalIp;

    /// Downloads the OpenVPN configuration: `.ovpn` (`text/plain`) or a zip, depending on the provider.
    fn vpn_config(id: u64) -> VpnConfig;

    /// Switches the proxy to another protocol (at most twice per order). Apply the `to` values of
    /// `changes`.
    fn change_protocol(id: u64, protocol: Protocol) -> ProtocolChange;

    /// Queues a recovery of a non-working private proxy. `replace_allowed`: allow replacing the equipment
    /// or the proxy (changes the credentials) when a reboot does not help. Poll it with `recovery(id)`.
    fn recover(id: u64, replace_allowed: bool) -> ProxyRecovery;

    /// A recovery; poll until `status` is not `None`.
    fn recovery(recovery_id: u64) -> ProxyRecovery;

    /// Creates the order feedback, or updates it (`None` fields keep their values).
    fn feedback(id: u64, params: &FeedbackParams) -> Feedback;
});

fn list(params: &OrdersListParams) -> Call<Page<BuyerOrder>> {
    Call::json(
        Request::get("v1/orders/buyer")
            .opt("from", params.from.as_deref())
            .opt("to", params.to.as_deref())
            .opt("page", params.page),
    )
}

fn update(id: u64, params: &UpdateOrderParams) -> Call<Order> {
    let body = object(vec![
        ("rotate_ip_freq", params.rotate_ip_freq.map(Value::from)),
        ("rotate_city_freq", params.rotate_city_freq.map(Value::from)),
        ("prolong_period", params.prolong_period.map(|p| json!(p))),
    ]);
    Call::data(Request::put(format!("v1/orders/{id}"), body))
}

fn rotate(id: u64) -> Call<OrderRotation> {
    Call::json(Request::post(format!("v1/orders/{id}/rotate"), None))
}

fn credentials(id: u64) -> Call<Credentials> {
    Call::data(Request::get(format!("v1/orders/{id}/credentials")))
}

fn external_ip(id: u64) -> Call<ExternalIp> {
    Call::json(Request::get(format!("v1/orders/{id}/external-ip")))
}

fn vpn_config(id: u64) -> Call<VpnConfig> {
    Call::raw(Request::get(format!("v1/orders/{id}/vpn-config")), file)
}

/// A file answer: errors are JSON as usual.
fn file(response: HttpResponse) -> Result<VpnConfig> {
    if !(200..300).contains(&response.status) {
        let body = parse_json(&response)?;
        return Err(api_error(&response, body).into());
    }
    let content_type = response
        .header("content-type")
        .unwrap_or("application/octet-stream")
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    let filename = response
        .header("content-disposition")
        .and_then(filename_of);
    Ok(VpnConfig {
        content_type,
        filename,
        bytes: response.body,
    })
}

/// `attachment; filename="config.ovpn"` (or `filename*=UTF-8''config.ovpn`) → `config.ovpn`.
fn filename_of(disposition: &str) -> Option<String> {
    disposition.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        let key = key.trim().to_ascii_lowercase();
        if key != "filename" && key != "filename*" {
            return None;
        }
        let value = value.trim();
        let value = value
            .get(..7)
            .filter(|p| p.eq_ignore_ascii_case("UTF-8''"))
            .map_or(value, |_| &value[7..]);
        let value = value.trim_matches('"');
        (!value.is_empty()).then(|| value.to_string())
    })
}

fn change_protocol(id: u64, protocol: Protocol) -> Call<ProtocolChange> {
    Call::data(Request::post(
        format!("v1/orders/{id}/protocol-change"),
        Some(json!({ "protocol": protocol })),
    ))
}

fn recover(id: u64, replace_allowed: bool) -> Call<ProxyRecovery> {
    Call::data(Request::post(
        format!("v1/orders/{id}/recover"),
        Some(json!({ "replace_allowed": replace_allowed })),
    ))
}

fn recovery(recovery_id: u64) -> Call<ProxyRecovery> {
    Call::data(Request::get(format!("v1/proxy-recoveries/{recovery_id}")))
}

fn feedback(id: u64, params: &FeedbackParams) -> Call<Feedback> {
    let body = object(vec![
        ("rating", params.rating.map(Value::from)),
        ("review", params.review.clone().map(Value::from)),
    ]);
    Call::data(Request::post(format!("v1/orders/{id}/feedback"), Some(body)))
}

#[cfg(test)]
mod tests {
    use super::filename_of;

    #[test]
    fn filenames() {
        assert_eq!(
            filename_of("attachment; filename=\"config.ovpn\"").as_deref(),
            Some("config.ovpn")
        );
        assert_eq!(
            filename_of("attachment; filename*=UTF-8''a.zip").as_deref(),
            Some("a.zip")
        );
        assert_eq!(filename_of("attachment; filename=x.ovpn").as_deref(), Some("x.ovpn"));
        assert_eq!(filename_of("inline"), None);
    }
}
