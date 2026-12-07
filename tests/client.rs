//! Client options, request encoding and response handling through a fake transport.

mod common;

use std::time::Duration;

use common::{Reply, client, country, fixture, network_error, no_content, ok, q, raw, status};
use onlineproxy_rs_api::types::{OfferParams, PoolsParams, Protocol, ProxyFilter, ProxyType};
use onlineproxy_rs_api::{
    ApiErrorKind, Client, DEFAULT_BASE_URL, Error, HttpResponse, Method, USER_AGENT,
};
use serde_json::json;

fn api(error: Error) -> onlineproxy_rs_api::ApiError {
    match error {
        Error::Api(e) => e,
        other => panic!("expected an API error, got {other:?}"),
    }
}

// ----- options and encoding -----

#[test]
fn user_agent_carries_the_crate_version() {
    assert_eq!(
        USER_AGENT,
        format!("onlineproxy-rs-api/{}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(DEFAULT_BASE_URL, "https://onlineproxy.io/api/");
}

#[tokio::test]
async fn sends_bearer_accept_and_user_agent_no_lang_unless_set() {
    let (client, fake) = client(vec![ok(fixture("get_api_client_v1_balance_200"))]);
    client.client().balance().await.unwrap();
    let call = fake.last();
    assert_eq!(call.method, Method::Get);
    assert_eq!(call.header("Authorization"), Some("Bearer test-key"));
    assert_eq!(call.header("Accept"), Some("application/json"));
    assert_eq!(call.header("User-Agent"), Some(USER_AGENT));
    assert_eq!(call.header("Content-Type"), None);
    assert!(call.query().is_empty());
    assert_eq!(call.timeout, Duration::from_secs(30));
}

#[tokio::test]
async fn applies_lang_timeout_and_a_base_url_without_trailing_slash() {
    let fake = common::Fake::new(vec![ok(json!({ "balance": "1.00" }))]);
    let client = Client::builder()
        .api_key("k")
        .base_url("https://api.test/api")
        .lang("ru")
        .timeout(Duration::from_secs(5))
        .build_with(fake.clone())
        .unwrap();
    client.client().balance().await.unwrap();
    let call = fake.last();
    assert_eq!(
        format!(
            "{}{}",
            call.url.origin().ascii_serialization(),
            call.url.path()
        ),
        "https://api.test/api/client/v1/balance"
    );
    assert_eq!(call.query(), q(&[("lang", "ru")]));
    assert_eq!(call.timeout, Duration::from_secs(5));
}

#[tokio::test]
async fn no_authorization_header_without_a_token_default_base() {
    let fake = common::Fake::new(vec![ok(json!({ "balance": "1.00" }))]);
    let client = Client::builder()
        .api_key("")
        .build_with(fake.clone())
        .unwrap();
    client.client().balance().await.unwrap();
    let call = fake.last();
    assert_eq!(call.header("Authorization"), None);
    assert_eq!(
        call.url.as_str(),
        "https://onlineproxy.io/api/client/v1/balance"
    );
}

#[test]
fn a_bad_base_url_is_a_config_error() {
    let error = Client::builder().base_url("not a url").build().unwrap_err();
    assert!(matches!(error, Error::Config(_)), "{error:?}");
}

#[tokio::test]
async fn lists_with_brackets_booleans_as_1_0_nested_filters_empty_omitted() {
    let (client, fake) = client(vec![
        ok(json!({ "data": [] })),
        ok(fixture("get_api_v1_sale_offer_200")),
    ]);
    let filter = ProxyFilter {
        geo_country: vec!["US".into(), "DE".into()],
        protocol: vec![Protocol::Http],
        ..ProxyFilter::default()
    };
    let params = PoolsParams {
        city_rotation: Some(false),
        ..PoolsParams::default()
    };
    client.sale().pools(&filter, &params).await.unwrap();
    let params = OfferParams {
        r#type: ProxyType::Shared,
        filters: ProxyFilter {
            city_rotation: Some(true),
            ..country("US")
        },
        period: 7,
        price: "1.50".into(),
        count: 3,
    };
    client.sale().offer(&params).await.unwrap();
    let calls = fake.calls();
    assert_eq!(
        calls[0].query(),
        q(&[
            ("geo_country[]", "US"),
            ("geo_country[]", "DE"),
            ("protocol[]", "http"),
            ("city_rotation", "0"),
        ])
    );
    assert_eq!(
        calls[1].query(),
        q(&[
            ("filters[geo_country][]", "US"),
            ("filters[city_rotation]", "1"),
            ("filters[type]", "shared"),
            ("period", "7"),
            ("price", "1.50"),
            ("count", "3"),
        ])
    );
}

// ----- response handling -----

#[tokio::test]
async fn status_401_and_403_are_auth_errors_with_the_server_message() {
    let (client, _) = client(vec![
        status(401, fixture("get_api_client_v1_balance_anon_401")),
        status(403, json!({ "message": "This action is unauthorized." })),
    ]);
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Auth);
    assert!(error.is_auth());
    assert_eq!(error.status, 401);
    assert_eq!(error.message, "Unauthenticated.");
    assert!(error.errors.is_empty());
    assert_eq!(error.body, json!({ "message": "Unauthenticated." }));
    assert_eq!(error.retry_after, None);
    let error = client.client().proxy(1).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Auth));
    assert_eq!(error.status(), Some(403));
}

#[tokio::test]
async fn status_404_is_not_found() {
    let (client, _) = client(vec![status(
        404,
        fixture("get_api_v1_proxy-recoveries_proxy_recovery_404"),
    )]);
    let error = api(client.orders().recovery(9).await.unwrap_err());
    assert!(error.is_not_found());
    assert_eq!(error.message, "ProxyRecovery not found.");
}

#[tokio::test]
async fn status_422_is_a_validation_error_with_errors() {
    let body = fixture("get_api_v1_sale_offer_422");
    let (client, _) = client(vec![status(422, body.clone())]);
    let params = OfferParams {
        r#type: ProxyType::Shared,
        filters: ProxyFilter::default(),
        period: 1,
        price: "1.00".into(),
        count: 1,
    };
    let error = api(client.sale().offer(&params).await.unwrap_err());
    assert!(error.is_validation());
    assert_eq!(error.status, 422);
    assert_eq!(
        error.errors["filters.type"],
        vec!["The filters.type field is required."]
    );
    assert_eq!(json!(error.errors), body["errors"]);
}

#[tokio::test]
async fn status_429_reads_retry_after_none_without_the_header() {
    let (client, _) = client(vec![
        Reply::Http(
            HttpResponse::new(
                429,
                fixture("post_api_client_v1_rotate_flow_429").to_string(),
            )
            .with_header("Retry-After", "120"),
        ),
        status(
            429,
            json!({ "message": "The limit of 25 active subscriptions has been reached" }),
        ),
    ]);
    let error = api(client.client().rotate(&"t".repeat(64)).await.unwrap_err());
    assert!(error.is_rate_limit());
    assert_eq!(error.retry_after, Some(120));
    assert_eq!(
        error.message,
        "Too many attempts. Try again in 120 seconds."
    );
    let params = onlineproxy_rs_api::types::SubscribeParams {
        email: "a@b.c".into(),
        ..Default::default()
    };
    let error = api(client.sale().subscribe(&params).await.unwrap_err());
    assert_eq!((error.status, error.retry_after), (429, None));
}

#[tokio::test]
async fn status_456_is_banned() {
    let (client, _) = client(vec![status(456, json!({ "message": "Banned" }))]);
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Banned);
    assert_eq!((error.status, error.message.as_str()), (456, "Banned"));
}

#[tokio::test]
async fn status_400_and_500_are_other_a_body_without_message_gets_the_reason() {
    let (client, _) = client(vec![
        status(400, fixture("get_api_client_v1_rotate_anon_400")),
        status(500, json!({})),
    ]);
    let error = api(client.client().rotate(&"t".repeat(64)).await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Other);
    assert_eq!(error.status, 400);
    assert_eq!(error.message, "Proxy expired or doesn't exist.");
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (500, "Internal Server Error")
    );
}

#[tokio::test]
async fn billing_quirk_200_error_is_an_api_error_with_status_200() {
    let (client, _) = client(vec![
        ok(json!({ "error": "Payment not found!" })),
        ok(json!({ "error": "WARNING_LOW_BALANCE" })),
    ]);
    let params = onlineproxy_rs_api::types::SaleOrderParams {
        period: 1,
        price: "1.00".into(),
        ..Default::default()
    };
    let error = api(client.sale().order_many(&params).await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Other);
    assert_eq!(error.status, 200);
    assert_eq!(error.message, "Payment not found!");
    assert!(error.errors.is_empty());
    assert_eq!(error.body, json!({ "error": "Payment not found!" }));
    let error = api(client.account().check_balance("1.00", 1).await.unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (200, "WARNING_LOW_BALANCE")
    );
}

#[tokio::test]
async fn a_non_json_body_is_a_transport_error_with_status_and_excerpt() {
    let html = format!("<html>{}</html>", "x".repeat(600));
    let (client, _) = client(vec![
        Reply::Http(HttpResponse::new(502, html.clone())),
        raw(200, "<html>ok</html>"),
    ]);
    match client.client().balance().await.unwrap_err() {
        Error::Transport { status, body, .. } => {
            assert_eq!(status, Some(502));
            assert_eq!(body, &html[..500]);
        }
        other => panic!("{other:?}"),
    }
    let error = client.client().balance().await.unwrap_err();
    assert!(matches!(
        error,
        Error::Transport {
            status: Some(200),
            ..
        }
    ));
}

#[tokio::test]
async fn a_network_failure_is_a_transport_error_without_status() {
    let (client, _) = client(vec![network_error("Network error: fetch failed")]);
    let error = client.client().balance().await.unwrap_err();
    assert!(matches!(error, Error::Transport { status: None, .. }));
    assert_eq!(error.to_string(), "Network error: fetch failed");
}

#[tokio::test]
async fn a_wrong_shape_is_a_decode_error() {
    let (client, _) = client(vec![ok(json!({ "balance": 5 }))]);
    let error = client.client().balance().await.unwrap_err();
    assert!(matches!(error, Error::Decode(_)), "{error:?}");
}

#[tokio::test]
async fn status_204_needs_no_body() {
    let (client, fake) = client(vec![no_content()]);
    client.client().set_fingerprint(5, None).await.unwrap();
    assert_eq!(fake.last().path(), "client/v1/proxies/5/fingerprint");
}

/// The default reqwest transport maps a request timeout to a transport error without status. A local
/// listener that accepts and never answers; the client's own 1 ms timeout, no test sleep.
#[tokio::test]
async fn reqwest_timeout_is_a_transport_error() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/", listener.local_addr().unwrap());
    let client = Client::builder()
        .base_url(base)
        .timeout(Duration::from_millis(1))
        .build()
        .unwrap();
    let error = client.client().balance().await.unwrap_err();
    match error {
        Error::Transport {
            status: None,
            message,
            ..
        } => assert!(message.starts_with("Request timed out"), "{message}"),
        other => panic!("{other:?}"),
    }
    drop(listener);
}
