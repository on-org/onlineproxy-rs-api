//! `client.client()` (Client API) through a fake transport with the captures as answers.

mod common;

use common::{client, country, fixture, js, no_content, ok, q, status};
use onlineproxy_rs_api::types::{
    OrderProxyParams, Protocol, ProxyFilter, ProxyType, UpdateProxyParams,
};
use onlineproxy_rs_api::{ApiErrorKind, Method};
use serde_json::json;

#[tokio::test]
async fn balance_get_money_stays_a_string() {
    let (client, fake) = client(vec![ok(fixture("get_api_client_v1_balance_200"))]);
    assert_eq!(client.client().balance().await.unwrap().balance, "97.50");
    assert_eq!(fake.last().method, Method::Get);
    assert_eq!(fake.last().path(), "client/v1/balance");
}

#[tokio::test]
async fn filters_objects_with_numeric_keys_become_lists_in_order() {
    let (client, fake) = client(vec![ok(fixture("get_api_client_v1_filters_200"))]);
    let filter = ProxyFilter {
        geo_country: vec!["US".into(), "DE".into()],
        r#type: vec![ProxyType::Private],
        ..ProxyFilter::default()
    };
    let filters = client.client().filters(&filter).await.unwrap();
    assert_eq!(fake.last().path(), "client/v1/filters");
    assert_eq!(
        fake.last().query(),
        q(&[
            ("geo_country[]", "US"),
            ("geo_country[]", "DE"),
            ("type[]", "private")
        ])
    );
    assert_eq!(
        js(&filters),
        json!({
            "geo_country": ["US", "DE", "GB"],
            "geo_region": ["New York", "Land Berlin", "England"],
            "geo_city": [
                { "geo_city": "New York", "geo_country": "US" },
                { "geo_city": "Berlin", "geo_country": "DE" },
                { "geo_city": "London", "geo_country": "GB" },
            ],
            "geo_operator": [
                { "geo_operator": "Verizon", "geo_country": "US" },
                { "geo_operator": "Telekom", "geo_country": "DE" },
                { "geo_operator": "EE", "geo_country": "GB" },
            ],
            "type": ["private", "shared"],
            "protocol": ["http", "socks5"],
        })
    );
}

#[tokio::test]
async fn filters_numeric_key_order_and_null_items() {
    let body = json!({
        "geo_country": { "10": "BG", "2": "RU", "0": null },
        "geo_region": [], "geo_city": [], "geo_operator": [], "type": ["shared"], "protocol": ["http"],
    });
    let (client, fake) = client(vec![ok(body)]);
    let filters = client
        .client()
        .filters(&ProxyFilter::default())
        .await
        .unwrap();
    assert_eq!(
        filters.geo_country,
        vec![None, Some("RU".into()), Some("BG".into())]
    );
    assert!(fake.last().query().is_empty());
}

#[tokio::test]
async fn tariffs_with_filters() {
    let (client, fake) = client(vec![ok(fixture("get_api_client_v1_tariffs_200"))]);
    let filter = ProxyFilter {
        geo_country: vec!["UA".into()],
        protocol: vec![Protocol::Http, Protocol::Socks5],
        ..ProxyFilter::default()
    };
    let tariffs = client.client().tariffs(&filter).await.unwrap();
    assert_eq!((tariffs[1].period, tariffs[1].price.as_str()), (7, "3.25"));
    assert_eq!(
        fake.last().query(),
        q(&[
            ("geo_country[]", "UA"),
            ("protocol[]", "http"),
            ("protocol[]", "socks5")
        ])
    );
}

#[tokio::test]
async fn order_posts_json_empty_filters_omitted() {
    let proxy = fixture("get_api_client_v1_proxies_order_flow_200");
    let (client, fake) = client(vec![status(201, proxy.clone()), status(201, proxy.clone())]);
    let params = OrderProxyParams {
        filters: ProxyFilter {
            r#type: vec![ProxyType::Private],
            city_rotation: Some(false),
            ..country("DE")
        },
        period: 1,
        price: "2.50".into(),
    };
    let bought = client.client().order(&params).await.unwrap();
    assert_eq!(js(&bought), proxy);
    let calls = fake.calls();
    assert_eq!(calls[0].method, Method::Post);
    assert_eq!(calls[0].path(), "client/v1/order");
    assert_eq!(calls[0].header("Content-Type"), Some("application/json"));
    assert_eq!(
        calls[0].body,
        Some(json!({
            "filters": { "geo_country": ["DE"], "type": ["private"], "city_rotation": false },
            "period": 1,
            "price": "2.50",
        }))
    );
    let params = OrderProxyParams {
        period: 7,
        price: "12.00".into(),
        ..OrderProxyParams::default()
    };
    client.client().order(&params).await.unwrap();
    assert_eq!(
        fake.calls()[1].body,
        Some(json!({ "period": 7, "price": "12.00" }))
    );
}

#[tokio::test]
async fn proxies_expired_as_1_0_omitted_when_unset() {
    let (client, fake) = client(vec![
        ok(fixture("get_api_client_v1_proxies_flow_200")),
        ok(fixture("get_api_client_v1_proxies_200")),
        ok(json!([])),
    ]);
    let list = client.client().proxies(None).await.unwrap();
    assert_eq!(list[0].id, 3122);
    assert_eq!(list[0].rotate_ip_freq_options, None);
    assert!(list[0].private);
    assert!(
        client
            .client()
            .proxies(Some(true))
            .await
            .unwrap()
            .is_empty()
    );
    client.client().proxies(Some(false)).await.unwrap();
    let queries: Vec<_> = fake.calls().iter().map(|c| c.query()).collect();
    assert_eq!(
        queries,
        vec![q(&[]), q(&[("expired", "1")]), q(&[("expired", "0")])]
    );
}

#[tokio::test]
async fn proxy_by_id_404_is_not_found() {
    let proxy = fixture("get_api_client_v1_proxies_order_flow_200");
    let (client, fake) = client(vec![
        ok(proxy.clone()),
        status(404, fixture("get_api_client_v1_proxies_order_404")),
    ]);
    assert_eq!(js(&client.client().proxy(3122).await.unwrap()), proxy);
    assert_eq!(fake.calls()[0].path(), "client/v1/proxies/3122");
    let error = client.client().proxy(1).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
    assert_eq!(error.api().unwrap().message, "Order not found.");
}

#[tokio::test]
async fn update_proxy_puts_422_carries_errors() {
    let (client, fake) = client(vec![
        ok(fixture("put_api_client_v1_proxies_order_flow_200")),
        status(422, fixture("put_api_client_v1_proxies_order_flow_422")),
    ]);
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(0),
        rotate_city_freq: Some(2),
    };
    assert_eq!(
        client
            .client()
            .update_proxy(3122, &params)
            .await
            .unwrap()
            .id,
        3122
    );
    let calls = fake.calls();
    assert_eq!(calls[0].method, Method::Put);
    assert_eq!(
        calls[0].body,
        Some(json!({ "rotate_ip_freq": 0, "rotate_city_freq": 2 }))
    );
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(61),
        ..UpdateProxyParams::default()
    };
    let error = client
        .client()
        .update_proxy(3122, &params)
        .await
        .unwrap_err();
    assert_eq!(
        error.api().unwrap().errors["rotate_ip_freq"],
        vec!["The rotate ip freq must not be greater than 60."]
    );
    assert_eq!(fake.calls()[1].body, Some(json!({ "rotate_ip_freq": 61 })));
}

#[tokio::test]
async fn rotate_city_posts_without_body() {
    let (client, fake) = client(vec![status(
        202,
        json!({ "message": "Proxy server within the city will be changed soon." }),
    )]);
    client.client().rotate_city(3122).await.unwrap();
    let call = fake.last();
    assert_eq!(call.method, Method::Post);
    assert_eq!(call.path(), "client/v1/proxies/3122/rotate-city");
    assert_eq!(call.body, None);
    assert_eq!(call.header("Content-Type"), None);
}

#[tokio::test]
async fn fingerprint_profiles_a_shared_proxy_is_400() {
    let (client, fake) = client(vec![
        ok(json!({ "profiles": ["Windows 7", "Linux"], "current": null })),
        status(
            400,
            fixture("get_api_client_v1_proxies_order_fingerprint-profiles_flow_400"),
        ),
    ]);
    let profiles = client.client().fingerprint_profiles(5).await.unwrap();
    assert_eq!(profiles.profiles, vec!["Windows 7", "Linux"]);
    assert_eq!(profiles.current, None);
    assert_eq!(
        fake.calls()[0].path(),
        "client/v1/proxies/5/fingerprint-profiles"
    );
    let error = client.client().fingerprint_profiles(5).await.unwrap_err();
    assert_eq!(error.status(), Some(400));
    assert_eq!(
        error.api().unwrap().message,
        "Provider doesn't support fingerprint."
    );
}

#[tokio::test]
async fn set_fingerprint_puts_the_value_or_null() {
    let (client, fake) = client(vec![no_content(), no_content()]);
    client
        .client()
        .set_fingerprint(5, Some("Linux"))
        .await
        .unwrap();
    client.client().set_fingerprint(5, None).await.unwrap();
    let calls: Vec<_> = fake
        .calls()
        .into_iter()
        .map(|c| (c.method, c.path().to_string(), c.body))
        .collect();
    let path = "client/v1/proxies/5/fingerprint".to_string();
    assert_eq!(
        calls,
        vec![
            (
                Method::Put,
                path.clone(),
                Some(json!({ "fingerprint": "Linux" }))
            ),
            (Method::Put, path, Some(json!({ "fingerprint": null }))),
        ]
    );
}

#[tokio::test]
async fn rotate_by_token_without_bearer_accepts_rotate_ip_url() {
    let token = "x".repeat(64);
    let url = fixture("get_api_client_v1_proxies_order_flow_200")["rotate_ip_url"]
        .as_str()
        .unwrap()
        .to_string();
    let (client, fake) = client(vec![
        status(202, fixture("get_api_client_v1_rotate_flow_202")),
        status(202, fixture("get_api_client_v1_rotate_flow_202")),
        status(422, fixture("get_api_client_v1_rotate_anon_422")),
    ]);
    client.client().rotate(&token).await.unwrap();
    client.client().rotate(&url).await.unwrap();
    for call in fake.calls() {
        assert_eq!(call.method, Method::Get);
        assert_eq!(call.path(), "client/v1/rotate");
        assert_eq!(call.query(), q(&[("token", &token)]));
        assert_eq!(call.header("Authorization"), None);
    }
    let error = client.client().rotate("").await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
    assert!(fake.calls()[2].query().is_empty());
}
