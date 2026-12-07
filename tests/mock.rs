//! `mock::MockOnlineProxy` (in-process transport) through the real clients: every operation, every control
//! helper, errors and cooldowns. No sockets, no real time: cooldowns move with `advance_clock`.

use std::collections::BTreeMap;
use std::time::Duration;

use onlineproxy_rs_api::mock::{MOCK_BASE_URL, MockOffer, MockOnlineProxy, MockOptions};
use onlineproxy_rs_api::types::{
    BatchOrderParams, DeferredOrderStatus, DeferredOrdersParams, FeedbackParams, OfferParams,
    OrderProxyParams, OrdersListParams, PoolsParams, Protocol, Proxy, ProxyFilter, ProxyType,
    SaleOrderParams, SubscribeParams, UpdateOrderParams, UpdateProxyParams,
};
use onlineproxy_rs_api::{
    ApiError, ApiErrorKind, BlockingTransport, Client, Error, HttpRequest, HttpResponse, Method,
};
use serde_json::{Value, json};

fn api(error: Error) -> ApiError {
    match error {
        Error::Api(e) => e,
        other => panic!("expected an API error, got {other:?}"),
    }
}

fn country(code: &str) -> ProxyFilter {
    ProxyFilter {
        geo_country: vec![code.into()],
        ..ProxyFilter::default()
    }
}

fn buy(filter: ProxyFilter, period: u32, price: &str) -> OrderProxyParams {
    OrderProxyParams {
        filters: filter,
        period,
        price: price.into(),
    }
}

/// A mock with one DE private proxy bought for a day.
async fn with_proxy(options: MockOptions) -> (MockOnlineProxy, Client, Proxy) {
    let mock = MockOnlineProxy::new(options);
    let client = mock.client().unwrap();
    let proxy = client
        .client()
        .order(&buy(country("DE"), 1, "2.50"))
        .await
        .unwrap();
    (mock, client, proxy)
}

async fn shared_proxy(client: &Client) -> Proxy {
    client
        .client()
        .order(&buy(country("US"), 1, "0.90"))
        .await
        .unwrap()
}

/// A raw request through the mock's transport: status, headers and parsed body as the server sends them.
fn raw(mock: &MockOnlineProxy, method: Method, path: &str, body: Option<Value>) -> HttpResponse {
    let request = HttpRequest {
        method,
        url: format!("https://x.test/api/{path}"),
        headers: vec![("Authorization".into(), "Bearer mock-key".into())],
        body: body.map(|b| b.to_string()),
        timeout: Duration::from_secs(1),
    };
    BlockingTransport::send(&mock.transport(), request).unwrap()
}

fn body(response: &HttpResponse) -> Value {
    serde_json::from_slice(&response.body).unwrap()
}

// ----- auth and transport -----

#[tokio::test]
async fn a_missing_or_wrong_token_is_401_unauthenticated() {
    let mock = MockOnlineProxy::default();
    for key in ["nope", ""] {
        let client = mock
            .builder()
            .api_key(key)
            .build_with(mock.transport())
            .unwrap();
        let error = api(client.client().balance().await.unwrap_err());
        assert_eq!(error.kind, ApiErrorKind::Auth);
        assert_eq!(
            (error.status, error.message.as_str()),
            (401, "Unauthenticated.")
        );
    }
}

#[tokio::test]
async fn rotate_catalog_and_countries_need_no_token() {
    let mock = MockOnlineProxy::default();
    let anon = mock
        .builder()
        .api_key("")
        .build_with(mock.transport())
        .unwrap();
    assert_eq!(anon.sale().catalog().await.unwrap().len(), 2);
    assert_eq!(anon.sale().countries().await.unwrap(), vec!["DE", "US"]);
    let error = anon.client().rotate(&"t".repeat(64)).await.unwrap_err();
    assert_eq!(error.status(), Some(400));
    let error = anon
        .sale()
        .pools(&ProxyFilter::default(), &PoolsParams::default())
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Auth));
}

#[tokio::test]
async fn the_transport_of_a_hand_built_client_any_base_url_logs_requests() {
    let mock = MockOnlineProxy::new(MockOptions {
        api_key: "k".into(),
        balance: "5.00".into(),
        ..MockOptions::default()
    });
    let client = Client::builder()
        .api_key("k")
        .lang("de")
        .build_with(mock.transport())
        .unwrap();
    assert_eq!(client.client().balance().await.unwrap().balance, "5.00");
    client.client().tariffs(&country("DE")).await.unwrap();
    let requests = mock.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, Method::Get);
    assert_eq!(requests[0].path, "client/v1/balance");
    assert_eq!(requests[0].query, vec![("lang".into(), "de".into())]);
    assert_eq!(requests[0].body, None);
    assert_eq!(requests[0].header("Authorization"), Some("Bearer k"));
    assert_eq!(requests[0].headers["accept"], "application/json");
    assert_eq!(requests[1].path, "client/v1/tariffs");
    assert_eq!(requests[1].query_all("geo_country[]"), vec!["DE"]);
    assert_eq!(requests[1].query_one("lang"), Some("de"));
    assert_eq!(MOCK_BASE_URL, "https://mock.onlineproxy.invalid/api/");
}

#[tokio::test]
async fn an_unknown_route_is_a_non_json_404_a_wrong_method_405() {
    let mock = MockOnlineProxy::default();
    let response = raw(&mock, Method::Get, "nope", None);
    assert_eq!(response.status, 404);
    assert!(serde_json::from_slice::<Value>(&response.body).is_err());
    assert_eq!(
        raw(&mock, Method::Post, "client/v1/balance", None).status,
        405
    );
    let error = mock
        .client()
        .unwrap()
        .orders()
        .recovery(1)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
}

// ----- client API -----

#[tokio::test]
async fn filters_in_stock_geo_country_object_with_more_than_2_countries() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();
    let filters = client
        .client()
        .filters(&ProxyFilter::default())
        .await
        .unwrap();
    assert_eq!(
        serde_json::to_value(&filters).unwrap(),
        json!({
            "geo_country": ["DE", "US"],
            "geo_region": ["Land Berlin", "New York"],
            "geo_city": [
                { "geo_city": "Berlin", "geo_country": "DE" },
                { "geo_city": "New York", "geo_country": "US" },
            ],
            "geo_operator": [
                { "geo_operator": "Vodafone", "geo_country": "DE" },
                { "geo_operator": "Verizon", "geo_country": "US" },
            ],
            "type": ["private", "shared"],
            "protocol": ["http", "socks5"],
        })
    );
    mock.add_offer(MockOffer {
        country: "GB".into(),
        r#type: ProxyType::Shared,
        operator: "EE".into(),
        city: "London".into(),
        region: None,
        protocol: vec![Protocol::Http],
        prices: BTreeMap::from([(1, "1.00".into())]),
        stock: 1,
        city_rotation: None,
    });
    let response = raw(&mock, Method::Get, "client/v1/filters", None);
    assert_eq!(
        body(&response)["geo_country"],
        json!({ "0": "DE", "2": "US", "4": "GB" })
    );
    let countries = |f: onlineproxy_rs_api::types::AvailableFilters| -> Vec<String> {
        f.geo_country.into_iter().flatten().collect()
    };
    let all = client
        .client()
        .filters(&ProxyFilter::default())
        .await
        .unwrap();
    assert_eq!(countries(all), vec!["DE", "US", "GB"]);
    let shared_socks = ProxyFilter {
        r#type: vec![ProxyType::Shared],
        protocol: vec![Protocol::Socks5],
        ..ProxyFilter::default()
    };
    let only_us = client.client().filters(&shared_socks).await.unwrap();
    assert_eq!(countries(only_us), vec!["US"]);
    mock.set_stock("US", ProxyType::Shared, 0);
    let shared = ProxyFilter {
        r#type: vec![ProxyType::Shared],
        ..ProxyFilter::default()
    };
    assert_eq!(
        countries(client.client().filters(&shared).await.unwrap()),
        vec!["GB"]
    );
}

#[tokio::test]
async fn tariffs_minimum_price_per_period() {
    let client = MockOnlineProxy::default().client().unwrap();
    let pairs = |t: Vec<onlineproxy_rs_api::types::Tariff>| -> Vec<(u32, String)> {
        t.into_iter().map(|t| (t.period, t.price)).collect()
    };
    let all = client
        .client()
        .tariffs(&ProxyFilter::default())
        .await
        .unwrap();
    assert_eq!(
        pairs(all),
        vec![(1, "0.90".into()), (7, "5.00".into()), (30, "18.00".into())]
    );
    let de = client.client().tariffs(&country("DE")).await.unwrap();
    assert_eq!(
        pairs(de),
        vec![
            (1, "2.50".into()),
            (7, "12.00".into()),
            (30, "40.00".into())
        ]
    );
    assert!(
        client
            .client()
            .tariffs(&country("FR"))
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn order_201_proxy_stock_and_balance_deterministic_token() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    assert_eq!(
        serde_json::to_value(&proxy).unwrap(),
        json!({
            "id": 1,
            "login": "user1",
            "password": "pass1",
            "protocol": "http",
            "host": "proxy1.mock.invalid",
            "port": 10001,
            "geo_country": "DE",
            "geo_city": "Berlin",
            "geo_operator": "Vodafone",
            "private": true,
            "rotate_ip_url": format!("https://onlineproxy.io/api/client/v1/rotate?token=t{:0>63}", 1),
            "rotate_ip_freq": 0,
            "rotate_ip_freq_options": null,
            "city_rotation": true,
            "rotate_city_freq": 0,
            "start_at": "2026-01-01T00:00:00.000000Z",
            "stop_at": "2026-01-02T00:00:00.000000Z",
        })
    );
    assert_eq!(mock.balance(), "97.50");
    assert_eq!(client.client().balance().await.unwrap().balance, "97.50");
    assert_eq!(mock.orders().len(), 1);
    let socks = ProxyFilter {
        protocol: vec![Protocol::Socks5],
        ..country("US")
    };
    let socks = client.client().order(&buy(socks, 7, "5.00")).await.unwrap();
    assert_eq!(socks.protocol, Protocol::Socks5);
    assert!(!socks.private);
    assert!(!socks.city_rotation);
}

#[tokio::test]
async fn order_422_invalid_400_wrong_price_no_stock_low_balance() {
    let mock = MockOnlineProxy::new(MockOptions {
        balance: "1.00".into(),
        ..MockOptions::default()
    });
    let client = mock.client().unwrap();
    let error = api(client
        .client()
        .order(&buy(ProxyFilter::default(), 0, "1"))
        .await
        .unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Validation);
    assert_eq!(
        error.errors["period"],
        vec!["The selected period is invalid."]
    );
    let error = api(client
        .client()
        .order(&buy(ProxyFilter::default(), 0, ""))
        .await
        .unwrap_err());
    assert_eq!(
        error.message,
        "The selected period is invalid. (and 1 more error)"
    );
    assert!(error.errors.contains_key("price"));
    let error = api(client
        .client()
        .order(&buy(country("DE"), 1, "2.40"))
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "No proxies available to order")
    );
    let error = api(client
        .client()
        .order(&buy(country("DE"), 1, "2.50"))
        .await
        .unwrap_err());
    assert_eq!((error.status, error.message.as_str()), (400, "Low Balance"));
    mock.set_balance("100.00");
    mock.set_stock("DE", ProxyType::Private, 0);
    let error = client
        .client()
        .order(&buy(country("DE"), 1, "2.50"))
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(400));
}

#[tokio::test]
async fn order_without_period_and_price_lists_both_required() {
    let mock = MockOnlineProxy::default();
    let response = raw(&mock, Method::Post, "client/v1/order", Some(json!({})));
    assert_eq!(response.status, 422);
    let body = body(&response);
    assert_eq!(
        body["message"],
        "The period field is required. (and 1 more error)"
    );
    assert_eq!(
        body["errors"]["price"],
        json!(["The price field is required."])
    );
}

#[tokio::test]
async fn proxies_proxy_expire_advance_clock_active_vs_finished() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let ids = |list: Vec<Proxy>| -> Vec<u64> { list.into_iter().map(|p| p.id).collect() };
    assert_eq!(
        ids(client.client().proxies(None).await.unwrap()),
        vec![proxy.id]
    );
    assert!(
        client
            .client()
            .proxies(Some(true))
            .await
            .unwrap()
            .is_empty()
    );
    mock.advance_clock(86_400);
    assert!(client.client().proxies(None).await.unwrap().is_empty());
    assert_eq!(
        ids(client.client().proxies(Some(true)).await.unwrap()),
        vec![proxy.id]
    );
    assert_eq!(client.client().proxy(proxy.id).await.unwrap().id, proxy.id);
    let error = api(client.client().proxy(99).await.unwrap_err());
    assert_eq!(
        (error.kind, error.message.as_str()),
        (ApiErrorKind::NotFound, "Order not found.")
    );
    let second = client
        .client()
        .order(&buy(country("DE"), 1, "2.50"))
        .await
        .unwrap();
    mock.expire(second.id);
    assert!(client.client().proxies(None).await.unwrap().is_empty());
}

#[test]
#[should_panic(expected = "no order 99")]
fn expire_of_an_unknown_order_panics() {
    MockOnlineProxy::default().expire(99);
}

#[tokio::test]
async fn update_proxy_changes_422_above_60_or_unsupported_city_400_expired() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(5),
        rotate_city_freq: Some(2),
    };
    let updated = client
        .client()
        .update_proxy(proxy.id, &params)
        .await
        .unwrap();
    assert_eq!((updated.rotate_ip_freq, updated.rotate_city_freq), (5, 2));
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(61),
        ..UpdateProxyParams::default()
    };
    let error = api(client
        .client()
        .update_proxy(proxy.id, &params)
        .await
        .unwrap_err());
    assert_eq!(
        error.errors["rotate_ip_freq"],
        vec!["The rotate ip freq must not be greater than 60."]
    );
    let shared = shared_proxy(&client).await;
    let params = UpdateProxyParams {
        rotate_city_freq: Some(8),
        ..UpdateProxyParams::default()
    };
    let error = client
        .client()
        .update_proxy(shared.id, &params)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
    mock.expire(proxy.id);
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(0),
        ..UpdateProxyParams::default()
    };
    let error = api(client
        .client()
        .update_proxy(proxy.id, &params)
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Proxy expired.")
    );
}

#[tokio::test]
async fn rotate_city_202_then_429_with_retry_after_then_allowed() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    client.client().rotate_city(proxy.id).await.unwrap();
    mock.advance_clock(30);
    let error = api(client.client().rotate_city(proxy.id).await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::RateLimit);
    assert_eq!(error.retry_after, Some(150));
    assert_eq!(
        error.message,
        "Too many attempts. Try again in 150 seconds."
    );
    mock.advance_clock(150);
    client.client().rotate_city(proxy.id).await.unwrap();
    let shared = shared_proxy(&client).await;
    let error = client.client().rotate_city(shared.id).await.unwrap_err();
    assert_eq!(error.status(), Some(400));
}

#[tokio::test]
async fn fingerprint_profiles_set_reset_422_unknown_400_shared() {
    let (_mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let profiles = client
        .client()
        .fingerprint_profiles(proxy.id)
        .await
        .unwrap();
    assert_eq!(profiles.current, None);
    assert!(profiles.profiles.contains(&"Linux".to_string()));
    client
        .client()
        .set_fingerprint(proxy.id, Some("Linux"))
        .await
        .unwrap();
    let current = |c: &Client| {
        let c = c.clone();
        async move {
            c.client()
                .fingerprint_profiles(proxy.id)
                .await
                .unwrap()
                .current
        }
    };
    assert_eq!(current(&client).await.as_deref(), Some("Linux"));
    let error = api(client
        .client()
        .set_fingerprint(proxy.id, Some("BeOS"))
        .await
        .unwrap_err());
    assert_eq!(
        error.errors["fingerprint"],
        vec!["Invalid fingerprint value."]
    );
    client
        .client()
        .set_fingerprint(proxy.id, None)
        .await
        .unwrap();
    assert_eq!(current(&client).await, None);
    let shared = shared_proxy(&client).await;
    let error = api(client
        .client()
        .fingerprint_profiles(shared.id)
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Provider doesn't support fingerprint.")
    );
    let error = client
        .client()
        .set_fingerprint(shared.id, None)
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(400));
    let error = client
        .client()
        .set_fingerprint(shared.id, Some("Linux"))
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(422));
}

#[tokio::test]
async fn rotate_by_token_202_429_within_120_s_400_unknown_or_expired_422_missing() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let url = proxy.rotate_ip_url.clone().unwrap();
    client.client().rotate(&url).await.unwrap();
    assert_eq!(
        mock.requests().last().unwrap().header("authorization"),
        None
    );
    mock.advance_clock(119);
    let error = api(client.client().rotate(&url).await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::RateLimit);
    assert_eq!(error.retry_after, Some(1));
    assert_eq!(error.message, "Too many attempts. Try again in 1 seconds.");
    mock.advance_clock(1);
    client.client().rotate(&url).await.unwrap();
    let error = api(client.client().rotate(&"u".repeat(64)).await.unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Proxy expired or doesn't exist.")
    );
    let error = api(client.client().rotate("").await.unwrap_err());
    assert_eq!(error.status, 422);
    assert_eq!(error.errors["token"], vec!["The token field is required."]);
    mock.expire(proxy.id);
    mock.advance_clock(200);
    let error = client.client().rotate(&url).await.unwrap_err();
    assert_eq!(error.status(), Some(400));
}

// ----- sale -----

#[tokio::test]
async fn catalog_shared_then_private_periods_null_when_out_of_stock() {
    let mock = MockOnlineProxy::default();
    let catalog = mock.client().unwrap().sale().catalog().await.unwrap();
    let types = |p: Option<&str>, q: Option<&str>| json!([{ "type": "shared", "price": p }, { "type": "private", "price": q }]);
    assert_eq!(
        serde_json::to_value(&catalog[0]).unwrap(),
        json!({
            "country": "DE",
            "types": types(None, Some("2.50")),
            "periods": [
                { "period": 1, "types": types(None, Some("2.50")) },
                { "period": 7, "types": types(None, Some("12.00")) },
                { "period": 30, "types": types(None, Some("40.00")) },
            ],
        })
    );
    assert_eq!(
        serde_json::to_value(&catalog[1].types).unwrap(),
        types(Some("0.90"), None)
    );
}

#[tokio::test]
async fn pools_one_item_per_period_country_type_price() {
    let client = MockOnlineProxy::default().client().unwrap();
    let params = PoolsParams {
        period: Some(7),
        ..PoolsParams::default()
    };
    let pools = client.sale().pools(&country("DE"), &params).await.unwrap();
    assert_eq!(
        serde_json::to_value(&pools).unwrap(),
        json!([{ "filters": { "geo_country": "DE", "type": "private" }, "count": 5, "price": "12.00", "period": 7 }])
    );
    let all = ProxyFilter::default();
    assert_eq!(
        client
            .sale()
            .pools(&all, &PoolsParams::default())
            .await
            .unwrap()
            .len(),
        6
    );
    let rotating = PoolsParams {
        city_rotation: Some(true),
        ..PoolsParams::default()
    };
    assert_eq!(client.sale().pools(&all, &rotating).await.unwrap().len(), 3);
}

#[tokio::test]
async fn offer_characteristics_400_short_stock_422_bad_count() {
    let client = MockOnlineProxy::default().client().unwrap();
    let params = |count| OfferParams {
        r#type: ProxyType::Private,
        filters: ProxyFilter::default(),
        period: 1,
        price: "2.50".into(),
        count,
    };
    let offer = client.sale().offer(&params(5)).await.unwrap();
    assert_eq!(
        serde_json::to_value(&offer).unwrap(),
        json!({
            "geo_city": ["Berlin"],
            "geo_operator": ["Vodafone"],
            "rotate": { "configurable": true, "freq": null },
            "network": ["4g"],
            "vpn": false,
            "fingerprint_supported": true,
        })
    );
    let error = client.sale().offer(&params(6)).await.unwrap_err();
    assert_eq!(error.status(), Some(400));
    let error = api(client.sale().offer(&params(11)).await.unwrap_err());
    assert_eq!(error.status, 422);
    assert!(error.errors.contains_key("count"));
}

#[tokio::test]
async fn order_many_at_the_pool_price_400_other_price_or_funds_422_showcase() {
    let mock = MockOnlineProxy::new(MockOptions {
        balance: "3.00".into(),
        ..MockOptions::default()
    });
    let client = mock.client().unwrap();
    let params = |price: &str| SaleOrderParams {
        period: 1,
        price: price.into(),
        ..SaleOrderParams::default()
    };
    let order = client
        .sale()
        .order_many(&SaleOrderParams {
            filters: country("DE"),
            ..params("2.50")
        })
        .await
        .unwrap();
    assert_eq!(order.id, 1);
    assert_eq!(
        (
            order.price.as_str(),
            order.fee.as_str(),
            order.income.as_str()
        ),
        ("2.50", "0.75", "1.75")
    );
    assert_eq!(order.ip_version, "IPv4");
    assert_eq!(order.geo_region.as_deref(), Some("Land Berlin"));
    assert_eq!(order.batch_order_id, None);
    assert_eq!(mock.balance(), "0.50");
    let error = api(client.sale().order_many(&params("2.49")).await.unwrap_err());
    assert_eq!(error.message, "No proxies available to order");
    let error = api(client.sale().order_many(&params("2.50")).await.unwrap_err());
    assert_eq!(error.message, "Insufficient funds.");
    let showcase = SaleOrderParams {
        proxy_id: Some(1),
        referrer_shop_id: Some("x".into()),
        ..params("2.50")
    };
    let error = api(client.sale().order_many(&showcase).await.unwrap_err());
    assert_eq!(error.status, 422);
    assert_eq!(error.errors["proxy_id"], vec!["The proxy_id is invalid."]);
}

#[tokio::test]
async fn batch_order_all_or_nothing_orders_carry_batch_order_id() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();
    let params = |filters| BatchOrderParams {
        filters,
        period: 1,
        price: "0.90".into(),
        count: 3,
    };
    let batch = client
        .sale()
        .batch_order(&params(country("US")))
        .await
        .unwrap();
    assert_eq!(
        (batch.id, batch.count, batch.status.as_str()),
        (1, 3, "new")
    );
    assert_eq!(batch.price, "0.90");
    assert_eq!(batch.filters.geo_country, vec!["US"]);
    assert!(batch.filters.r#type.is_empty());
    assert!(!batch.filters.city_rotation);
    let batches: Vec<_> = mock.orders().iter().map(|o| o.batch_order_id).collect();
    assert_eq!(batches, vec![Some(1); 3]);
    assert_eq!(mock.balance(), "97.30");
    let error = client
        .sale()
        .batch_order(&params(ProxyFilter::default()))
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(400));
    assert_eq!(mock.orders().len(), 3);
    let page = client
        .orders()
        .list(&OrdersListParams::default())
        .await
        .unwrap();
    let batches: Vec<_> = page.data.iter().map(|o| o.order.batch_order_id).collect();
    assert_eq!(batches, vec![Some(1); 3]);
}

#[tokio::test]
async fn subscribe_201_identical_200_400_in_stock_429_at_25() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();
    let params = |email: &str, period| SubscribeParams {
        filters: country("DE"),
        period,
        email: email.into(),
    };
    let error = api(client
        .sale()
        .subscribe(&params("me@example.com", None))
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Proxy in stock")
    );
    mock.set_stock("DE", ProxyType::Private, 0);
    let sub = client
        .sale()
        .subscribe(&params("me@example.com", Some(7)))
        .await
        .unwrap();
    assert_eq!(sub.email, "me@example.com");
    assert_eq!(sub.period, Some(7));
    assert_eq!(sub.satisfied_at, None);
    assert_eq!(sub.filters.geo_country, vec!["DE"]);
    let again = client
        .sale()
        .subscribe(&params("me@example.com", Some(7)))
        .await
        .unwrap();
    assert_eq!(again, sub);
    for i in 1..25 {
        client
            .sale()
            .subscribe(&params(&format!("u{i}@example.com"), None))
            .await
            .unwrap();
    }
    let error = api(client
        .sale()
        .subscribe(&params("last@example.com", None))
        .await
        .unwrap_err());
    assert_eq!(
        (error.kind, error.retry_after),
        (ApiErrorKind::RateLimit, None)
    );
    let bad = SubscribeParams {
        email: "not-an-email".into(),
        ..SubscribeParams::default()
    };
    let error = client.sale().subscribe(&bad).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
}

#[tokio::test]
async fn deferred_orders_create_without_debit_list_filter_status_and_recent() {
    let mock = MockOnlineProxy::new(MockOptions {
        balance: "0.00".into(),
        ..MockOptions::default()
    });
    let client = mock.client().unwrap();
    let params = SaleOrderParams {
        filters: country("DE"),
        period: 1,
        price: "2.50".into(),
        ..SaleOrderParams::default()
    };
    let deferred = client.sale().create_deferred_order(&params).await.unwrap();
    assert_eq!(deferred.status, DeferredOrderStatus::New);
    assert_eq!(deferred.price, "2.50");
    assert_eq!(deferred.order_id, None);
    assert_eq!(deferred.filters.geo_country, vec!["DE"]);
    assert_eq!(mock.balance(), "0.00");
    let list = |status, recent| {
        let client = client.clone();
        async move {
            client
                .sale()
                .deferred_orders(&DeferredOrdersParams { status, recent })
                .await
                .unwrap()
        }
    };
    assert_eq!(list(None, None).await, vec![deferred.clone()]);
    assert!(
        list(Some(DeferredOrderStatus::Success), None)
            .await
            .is_empty()
    );
    mock.advance_clock(31 * 60);
    assert!(list(None, Some(true)).await.is_empty());
    let error = client
        .sale()
        .create_deferred_order(&SaleOrderParams {
            period: 1,
            price: "9.99".into(),
            ..SaleOrderParams::default()
        })
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(400));
}

// ----- orders -----

#[tokio::test]
async fn list_newest_first_15_per_page_links_meta_from_to() {
    let mock = MockOnlineProxy::new(MockOptions {
        balance: "1000.00".into(),
        offers: vec![MockOffer {
            country: "DE".into(),
            r#type: ProxyType::Private,
            operator: "O2".into(),
            city: "Munich".into(),
            region: None,
            protocol: vec![Protocol::Http],
            prices: BTreeMap::from([(1, "1.00".into())]),
            stock: 20,
            city_rotation: None,
        }],
        ..MockOptions::default()
    });
    let client = mock.client().unwrap();
    for _ in 0..16 {
        client
            .client()
            .order(&buy(ProxyFilter::default(), 1, "1.00"))
            .await
            .unwrap();
        mock.advance_clock(60);
    }
    let list = |params: OrdersListParams| {
        let client = client.clone();
        async move { client.orders().list(&params).await.unwrap() }
    };
    let first = list(OrdersListParams::default()).await;
    assert_eq!(first.data.len(), 15);
    assert_eq!(first.data[0].order.id, 16);
    let meta = &first.meta;
    assert_eq!(
        (
            meta.current_page,
            meta.last_page,
            meta.from,
            meta.to,
            meta.total,
            meta.per_page
        ),
        (1, 2, Some(1), Some(15), 16, 15)
    );
    assert_eq!(
        first.links.next.as_deref(),
        Some("https://onlineproxy.io/api/v1/orders/buyer?page=2")
    );
    let second = list(OrdersListParams {
        page: Some(2),
        ..OrdersListParams::default()
    })
    .await;
    let ids: Vec<u64> = second.data.iter().map(|o| o.order.id).collect();
    assert_eq!(ids, vec![1]);
    let empty = list(OrdersListParams {
        page: Some(3),
        ..OrdersListParams::default()
    })
    .await;
    assert_eq!((empty.meta.from, empty.meta.to), (None, None));
    let window = list(OrdersListParams {
        from: Some("2026-01-01T00:01:00Z".into()),
        to: Some("2026-01-01T00:02:00Z".into()),
        page: None,
    })
    .await;
    let ids: Vec<u64> = window.data.iter().map(|o| o.order.id).collect();
    assert_eq!(ids, vec![3, 2]);
}

#[tokio::test]
async fn update_rotation_and_prolong_period_422_unavailable_400_expired() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let params = UpdateOrderParams {
        rotate_ip_freq: Some(10),
        prolong_period: Some(Some(7)),
        ..UpdateOrderParams::default()
    };
    let order = client.orders().update(proxy.id, &params).await.unwrap();
    assert_eq!((order.rotate_ip_freq, order.prolong_period), (10, Some(7)));
    let off = UpdateOrderParams {
        prolong_period: Some(None),
        ..UpdateOrderParams::default()
    };
    let order = client.orders().update(proxy.id, &off).await.unwrap();
    assert_eq!(order.prolong_period, None);
    let unavailable = UpdateOrderParams {
        prolong_period: Some(Some(14)),
        ..UpdateOrderParams::default()
    };
    let error = api(client
        .orders()
        .update(proxy.id, &unavailable)
        .await
        .unwrap_err());
    assert_eq!(
        error.errors["prolong_period"],
        vec!["The selected renewal period is not available."]
    );
    mock.expire(proxy.id);
    let error = api(client
        .orders()
        .update(proxy.id, &UpdateOrderParams::default())
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Proxy expired.")
    );
}

#[tokio::test]
async fn rotate_202_429_within_60_s_ip_rotated_at_set() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    assert_eq!(
        client
            .orders()
            .rotate(proxy.id)
            .await
            .unwrap()
            .rotate_ip_available_in,
        60
    );
    mock.advance_clock(59);
    let error = api(client.orders().rotate(proxy.id).await.unwrap_err());
    assert_eq!(
        (error.kind, error.retry_after),
        (ApiErrorKind::RateLimit, Some(1))
    );
    mock.advance_clock(1);
    client.orders().rotate(proxy.id).await.unwrap();
    let page = client
        .orders()
        .list(&OrdersListParams::default())
        .await
        .unwrap();
    assert_eq!(
        page.data[0].order.ip_rotated_at.as_deref(),
        Some("2026-01-01T00:01:00.000000Z")
    );
}

#[tokio::test]
async fn credentials_external_ip_vpn_config_400_once_expired() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let credentials = client.orders().credentials(proxy.id).await.unwrap();
    assert_eq!(
        serde_json::to_value(&credentials).unwrap(),
        json!({ "protocol": "http", "host": "proxy1.mock.invalid", "port": 10001, "login": "user1", "password": "pass1" })
    );
    assert_eq!(
        client.orders().external_ip(proxy.id).await.unwrap().ip,
        "192.0.2.1"
    );
    let vpn = client.orders().vpn_config(proxy.id).await.unwrap();
    assert_eq!(vpn.content_type, "text/plain");
    assert_eq!(vpn.filename.as_deref(), Some("config.ovpn"));
    assert!(
        String::from_utf8(vpn.bytes)
            .unwrap()
            .contains("remote proxy1.mock.invalid")
    );
    mock.expire(proxy.id);
    let errors = [
        client.orders().credentials(proxy.id).await.unwrap_err(),
        client.orders().external_ip(proxy.id).await.unwrap_err(),
        client.orders().vpn_config(proxy.id).await.unwrap_err(),
    ];
    for error in errors {
        let error = api(error);
        assert_eq!(
            (error.status, error.message.as_str()),
            (400, "Order is not on sale")
        );
    }
    let error = client.orders().vpn_config(99).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
}

#[tokio::test]
async fn change_protocol_201_422_same_400_after_two_changes() {
    let (_mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let change = client
        .orders()
        .change_protocol(proxy.id, Protocol::Socks5)
        .await
        .unwrap();
    assert_eq!(change.order_id, proxy.id);
    assert_eq!(
        serde_json::to_value(&change.changes).unwrap(),
        json!({
            "protocol": { "from": "http", "to": "socks5" },
            "port": { "from": 10001, "to": 20001 },
            "login": null, "password": null, "host": null, "proxy_id": null,
        })
    );
    let credentials = client.orders().credentials(proxy.id).await.unwrap();
    assert_eq!(
        (credentials.protocol, credentials.port),
        (Protocol::Socks5, 20001)
    );
    let error = client
        .orders()
        .change_protocol(proxy.id, Protocol::Socks5)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
    client
        .orders()
        .change_protocol(proxy.id, Protocol::Http)
        .await
        .unwrap();
    let error = api(client
        .orders()
        .change_protocol(proxy.id, Protocol::Socks5)
        .await
        .unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Protocol change is not available.")
    );
}

#[tokio::test]
async fn recover_and_recovery_success_400_shared_404_unknown() {
    let (_mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let recovery = client.orders().recover(proxy.id, true).await.unwrap();
    assert_eq!(recovery.order_id, proxy.id);
    assert!(recovery.replace_allowed);
    assert_eq!(recovery.status.as_deref(), Some("success"));
    assert_eq!(recovery.available_in, 0);
    assert_eq!(
        client.orders().recovery(recovery.id).await.unwrap(),
        recovery
    );
    let error = api(client.orders().recovery(999).await.unwrap_err());
    assert_eq!(
        (error.kind, error.message.as_str()),
        (ApiErrorKind::NotFound, "ProxyRecovery not found.")
    );
    let shared = shared_proxy(&client).await;
    let error = api(client.orders().recover(shared.id, false).await.unwrap_err());
    assert_eq!(
        (error.status, error.message.as_str()),
        (400, "Recovery is not supported.")
    );
}

#[tokio::test]
async fn feedback_201_then_update_keeps_omitted_fields_422_short_review() {
    let (mock, client, proxy) = with_proxy(MockOptions::default()).await;
    let created = client
        .orders()
        .feedback(
            proxy.id,
            &FeedbackParams {
                rating: Some(true),
                review: None,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (created.order_id, created.rating, created.review.as_deref()),
        (proxy.id, Some(true), None)
    );
    let updated = client
        .orders()
        .feedback(
            proxy.id,
            &FeedbackParams {
                rating: None,
                review: Some("Works fine".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        (updated.id, updated.rating, updated.review.as_deref()),
        (created.id, Some(true), Some("Works fine"))
    );
    let response = raw(
        &mock,
        Method::Post,
        &format!("v1/orders/{}/feedback", proxy.id),
        Some(json!({ "rating": false })),
    );
    assert_eq!(response.status, 200);
    let error = client
        .orders()
        .feedback(
            proxy.id,
            &FeedbackParams {
                rating: None,
                review: Some("no".into()),
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error.status(), Some(422));
}

// ----- account -----

#[tokio::test]
async fn payment_check_balance_periods_fee() {
    let (_mock, client, _proxy) = with_proxy(MockOptions::default()).await;
    let balances = client.account().payment().await.unwrap();
    let payment = balances.payment.unwrap();
    assert_eq!((payment.balance, payment.spent), (97.5, 2.5));
    assert_eq!(balances.bonus, None);
    let check = client.account().check_balance("40.00", 3).await.unwrap();
    assert_eq!(
        serde_json::to_value(&check).unwrap(),
        json!({
            "enough": false, "lack": "22.50", "bonus_usage": "0.00", "bonus_left": "0.00",
            "bonus_credit": "0.00", "balance_usage": "97.50", "balance_left": "0.00",
        })
    );
    let check = client.account().check_balance("1.00", 2).await.unwrap();
    assert!(check.enough);
    assert_eq!(
        (check.balance_usage.as_str(), check.balance_left.as_str()),
        ("2.00", "95.50")
    );
    let error = client
        .account()
        .check_balance("1.00", 11)
        .await
        .unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Validation));
    assert_eq!(
        client.account().periods().await.unwrap(),
        vec![1, 7, 14, 30]
    );
    let fee = client.account().fee().await.unwrap();
    assert_eq!((fee.percent, fee.min.as_str()), (30.0, "0.30"));
}

// ----- control API -----

#[tokio::test]
async fn fail_next_default_bodies_path_filter_retry_after_456_billing_quirk() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();
    mock.fail_next(401, None);
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(
        (error.kind, error.message.as_str()),
        (ApiErrorKind::Auth, "Unauthenticated.")
    );
    mock.fail_next(404, None);
    let error = client.client().balance().await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
    mock.fail_next(
        422,
        Some(json!({ "message": "Bad.", "errors": { "period": ["Bad."] } })),
    );
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(error.errors["period"], vec!["Bad."]);
    mock.fail_next(429, None);
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!(
        (error.kind, error.retry_after, error.message.as_str()),
        (ApiErrorKind::RateLimit, Some(60), "Too Many Attempts.")
    );
    mock.fail_next(456, None);
    let error = client.client().balance().await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Banned));
    mock.fail_next(400, Some(json!({ "message": "Nope" })));
    let error = api(client.client().balance().await.unwrap_err());
    assert_eq!((error.status, error.message.as_str()), (400, "Nope"));

    mock.fail_next_on(
        "v1/sale/order",
        200,
        Some(json!({ "error": "WARNING_LOW_BALANCE" })),
    );
    assert_eq!(client.client().balance().await.unwrap().balance, "100.00");
    let params = SaleOrderParams {
        period: 1,
        price: "2.50".into(),
        ..SaleOrderParams::default()
    };
    let error = api(client.sale().order_many(&params).await.unwrap_err());
    assert_eq!(error.kind, ApiErrorKind::Other);
    assert_eq!(
        (error.status, error.message.as_str()),
        (200, "WARNING_LOW_BALANCE")
    );
    assert!(mock.orders().is_empty());
}

#[tokio::test]
async fn fail_next_transport_non_json_once() {
    let mock = MockOnlineProxy::default();
    let client = mock.client().unwrap();
    mock.fail_next_transport(502);
    let error = client.client().balance().await.unwrap_err();
    assert!(matches!(
        error,
        Error::Transport {
            status: Some(502),
            ..
        }
    ));
    mock.fail_next_transport_on("v1/config/fee", 503);
    client.client().balance().await.unwrap();
    let error = client.account().fee().await.unwrap_err();
    assert!(matches!(
        error,
        Error::Transport {
            status: Some(503),
            ..
        }
    ));
    client.account().fee().await.unwrap();
}

#[tokio::test]
async fn set_balance_add_offer_set_stock() {
    let mock = MockOnlineProxy::default();
    mock.set_balance("0.50");
    assert_eq!(mock.balance(), "0.50");
    mock.add_offer(MockOffer {
        country: "FR".into(),
        r#type: ProxyType::Shared,
        operator: "Orange".into(),
        city: "Paris".into(),
        region: None,
        protocol: vec![Protocol::Http],
        prices: BTreeMap::from([(14, "0.40".into())]),
        stock: 1,
        city_rotation: None,
    });
    let tariffs = mock
        .client()
        .unwrap()
        .client()
        .tariffs(&country("FR"))
        .await
        .unwrap();
    let pairs: Vec<_> = tariffs.into_iter().map(|t| (t.period, t.price)).collect();
    assert_eq!(pairs, vec![(14, "0.40".to_string())]);
}

#[test]
#[should_panic(expected = "amount must be a decimal string")]
fn set_balance_rejects_more_than_2_decimals() {
    MockOnlineProxy::default().set_balance("1.234");
}

#[test]
#[should_panic(expected = "no offer FR/private")]
fn set_stock_of_an_unknown_offer_panics() {
    MockOnlineProxy::default().set_stock("FR", ProxyType::Private, 1);
}

#[test]
#[should_panic(expected = "balance must be a decimal string")]
fn options_balance_is_validated() {
    MockOnlineProxy::new(MockOptions {
        balance: "x".into(),
        ..MockOptions::default()
    });
}

#[tokio::test]
async fn clock_option_sets_the_start_reset_restores_everything() {
    // 2030-05-01T12:00:00Z
    let mock = MockOnlineProxy::new(MockOptions {
        clock: 1_903_867_200,
        ..MockOptions::default()
    });
    let client = mock.client().unwrap();
    let proxy = client
        .client()
        .order(&buy(country("DE"), 7, "12.00"))
        .await
        .unwrap();
    assert_eq!(proxy.start_at, "2030-05-01T12:00:00.000000Z");
    assert_eq!(proxy.stop_at, "2030-05-08T12:00:00.000000Z");
    mock.advance_clock(100);
    mock.fail_next(500, None);
    mock.set_stock("DE", ProxyType::Private, 0);
    mock.reset();
    assert!(mock.orders().is_empty());
    assert!(mock.requests().is_empty());
    assert_eq!(mock.balance(), "100.00");
    assert_eq!(client.client().balance().await.unwrap().balance, "100.00");
    let again = client
        .client()
        .order(&buy(country("DE"), 7, "12.00"))
        .await
        .unwrap();
    assert_eq!(again.id, 1);
    assert_eq!(again.start_at, "2030-05-01T12:00:00.000000Z");
}

#[tokio::test]
async fn orders_returns_copies() {
    let (mock, _client, proxy) = with_proxy(MockOptions::default()).await;
    let mut copy = mock.orders().remove(0);
    copy.stop_at = 0;
    assert!(mock.orders()[0].stop_at > 0);
    assert_eq!(copy.id, proxy.id);
}

#[test]
fn the_blocking_client_on_the_mock() {
    let mock = MockOnlineProxy::default();
    let client = mock.client_blocking().unwrap();
    let proxy = client
        .client()
        .order(&buy(country("DE"), 1, "2.50"))
        .unwrap();
    client
        .client()
        .rotate(proxy.rotate_ip_url.as_deref().unwrap())
        .unwrap();
    let error = client.orders().rotate(99).unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
    assert_eq!(mock.balance(), "97.50");
}
