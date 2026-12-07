//! Blocking client: the same calls and the same requests as the async one.

mod common;

use common::{blocking, fixture, network_error, no_content, ok, q, status};
use onlineproxy_rs_api::types::{OrdersListParams, ProxyFilter};
use onlineproxy_rs_api::{ApiErrorKind, Error, Method};
use serde_json::json;

#[test]
fn sections_send_the_same_requests_as_async() {
    let (client, fake) = blocking(vec![
        ok(fixture("get_api_client_v1_balance_200")),
        ok(fixture("get_api_client_v1_filters_200")),
        no_content(),
        ok(fixture("get_api_v1_sale_countries_anon_200")),
        ok(fixture("get_api_v1_orders_buyer_200")),
        ok(fixture("get_api_v1_config_fee_200")),
    ]);
    assert_eq!(client.client().balance().unwrap().balance, "97.50");
    let filter = ProxyFilter {
        geo_country: vec!["DE".into()],
        ..ProxyFilter::default()
    };
    assert_eq!(
        client.client().filters(&filter).unwrap().geo_country.len(),
        3
    );
    client.client().set_fingerprint(5, Some("Linux")).unwrap();
    assert_eq!(client.sale().countries().unwrap(), vec!["AD", "AE", "AF"]);
    let page = client.orders().list(&OrdersListParams::default()).unwrap();
    assert_eq!(page.meta.per_page, 15);
    assert_eq!(client.account().fee().unwrap().min, "0.30");

    let calls = fake.calls();
    let summary: Vec<_> = calls
        .iter()
        .map(|c| (c.method, c.path().to_string()))
        .collect();
    assert_eq!(
        summary,
        vec![
            (Method::Get, "client/v1/balance".into()),
            (Method::Get, "client/v1/filters".into()),
            (Method::Put, "client/v1/proxies/5/fingerprint".into()),
            (Method::Get, "v1/sale/countries".into()),
            (Method::Get, "v1/orders/buyer".into()),
            (Method::Get, "v1/config/fee".into()),
        ]
    );
    assert_eq!(calls[1].query(), q(&[("geo_country[]", "DE")]));
    assert_eq!(calls[2].body, Some(json!({ "fingerprint": "Linux" })));
    assert_eq!(calls[3].header("Authorization"), None);
    assert_eq!(calls[0].header("Authorization"), Some("Bearer test-key"));
}

#[test]
fn errors_map_the_same_way() {
    let (client, _) = blocking(vec![
        status(404, fixture("get_api_client_v1_proxies_order_404")),
        network_error("Network error: down"),
    ]);
    let error = client.client().proxy(1).unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
    let error = client.client().balance().unwrap_err();
    assert!(matches!(error, Error::Transport { status: None, .. }));
}

/// The default blocking reqwest transport maps a request timeout to a transport error. A local listener
/// that accepts and never answers.
#[test]
fn blocking_reqwest_timeout_is_a_transport_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/", listener.local_addr().unwrap());
    let client = onlineproxy_rs_api::blocking::Client::builder()
        .base_url(base)
        .timeout(std::time::Duration::from_millis(1))
        .build_blocking()
        .unwrap();
    match client.client().balance().unwrap_err() {
        Error::Transport {
            status: None,
            message,
            ..
        } => {
            assert!(message.starts_with("Request timed out"), "{message}")
        }
        other => panic!("{other:?}"),
    }
    drop(listener);
}
