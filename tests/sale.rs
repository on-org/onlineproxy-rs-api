//! `client.sale()` through a fake transport with the captures as answers.

mod common;

use common::{client, country, fixture, js, ok, q, status};
use onlineproxy_rs_api::Method;
use onlineproxy_rs_api::types::{
    BatchOrderParams, DeferredOrderStatus, DeferredOrdersParams, OfferParams, PoolsParams,
    ProxyFilter, ProxyType, SaleOrderParams, SubscribeParams,
};
use serde_json::{Value, json};

fn order() -> Value {
    fixture("put_api_v1_orders_order_flow_200")["data"].clone()
}

fn sale_filters() -> Value {
    json!({ "geo_country": ["DE"], "geo_region": [], "geo_city": [], "geo_operator": [], "type": ["private"], "protocol": [], "city_rotation": false })
}

#[tokio::test]
async fn catalog_without_token_no_data_wrapper() {
    let body = fixture("get_api_v1_sale_catalog_anon_200");
    let (client, fake) = client(vec![ok(body.clone())]);
    let catalog = client.sale().catalog().await.unwrap();
    assert_eq!(js(&catalog), body);
    let periods: Vec<u32> = catalog[0].periods.iter().map(|p| p.period).collect();
    assert_eq!(periods, vec![1, 7, 30]);
    assert_eq!(fake.last().path(), "v1/sale/catalog");
    assert_eq!(fake.last().header("Authorization"), None);
}

#[tokio::test]
async fn countries_without_token_unwrapped() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_sale_countries_anon_200"))]);
    assert_eq!(
        client.sale().countries().await.unwrap(),
        vec!["AD", "AE", "AF"]
    );
    assert_eq!(fake.last().path(), "v1/sale/countries");
    assert_eq!(fake.last().header("Authorization"), None);
}

#[tokio::test]
async fn pools_with_filters_period_and_city_rotation() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_sale_pools_200"))]);
    let filter = ProxyFilter {
        r#type: vec![ProxyType::Shared, ProxyType::Private],
        ..ProxyFilter::default()
    };
    let params = PoolsParams {
        period: Some(1),
        city_rotation: Some(true),
    };
    let pools = client.sale().pools(&filter, &params).await.unwrap();
    assert_eq!(
        js(&pools[2]),
        json!({ "filters": { "geo_country": "US", "type": "private" }, "count": 2, "price": "4.00", "period": 1 })
    );
    assert_eq!(fake.last().header("Authorization"), Some("Bearer test-key"));
    assert_eq!(
        fake.last().query(),
        q(&[
            ("type[]", "shared"),
            ("type[]", "private"),
            ("period", "1"),
            ("city_rotation", "1"),
        ])
    );
}

#[tokio::test]
async fn offer_filters_nested_type_single() {
    let (client, fake) = client(vec![ok(fixture("get_api_v1_sale_offer_200"))]);
    let params = OfferParams {
        r#type: ProxyType::Shared,
        filters: ProxyFilter {
            geo_city: vec!["Kyiv".into()],
            r#type: vec![ProxyType::Private], // ignored: `type` is the single value above
            ..ProxyFilter::default()
        },
        period: 7,
        price: "3.25".into(),
        count: 1,
    };
    let offer = client.sale().offer(&params).await.unwrap();
    assert_eq!(offer.geo_city, vec!["Kyiv"]);
    let rotate = offer.rotate.unwrap();
    assert!(!rotate.configurable);
    assert_eq!(rotate.freq, Some(vec![3]));
    assert!(!offer.vpn);
    assert_eq!(fake.last().path(), "v1/sale/offer");
    assert_eq!(
        fake.last().query(),
        q(&[
            ("filters[geo_city][]", "Kyiv"),
            ("filters[type]", "shared"),
            ("period", "7"),
            ("price", "3.25"),
            ("count", "1"),
        ])
    );
}

#[tokio::test]
async fn order_many_posts_unwrapped_order() {
    let (client, fake) = client(vec![
        status(201, json!({ "data": order() })),
        status(201, json!({ "data": order() })),
    ]);
    let params = SaleOrderParams {
        filters: country("DE"),
        period: 1,
        price: "2.50".into(),
        ..SaleOrderParams::default()
    };
    assert_eq!(
        js(&client.sale().order_many(&params).await.unwrap()),
        order()
    );
    let calls = fake.calls();
    assert_eq!(calls[0].method, Method::Post);
    assert_eq!(calls[0].path(), "v1/sale/order");
    assert_eq!(
        calls[0].body,
        Some(json!({ "filters": { "geo_country": ["DE"] }, "period": 1, "price": "2.50" }))
    );
    let params = SaleOrderParams {
        filters: ProxyFilter {
            r#type: vec![ProxyType::Private],
            ..ProxyFilter::default()
        },
        period: 7,
        price: "1.00".into(),
        proxy_id: Some(9),
        referrer_shop_id: Some("shop1".into()),
    };
    client.sale().order_many(&params).await.unwrap();
    assert_eq!(
        fake.calls()[1].body,
        Some(json!({
            "filters": { "type": ["private"] }, "period": 7, "price": "1.00", "proxy_id": 9, "referrer_shop_id": "shop1",
        }))
    );
}

#[tokio::test]
async fn batch_order_posts() {
    let batch = json!({ "id": 4, "user_id": 1, "filters": sale_filters(), "period": 7, "price": "12.00", "count": 3, "status": "new", "created_at": "x", "updated_at": "x" });
    let (client, fake) = client(vec![status(201, json!({ "data": batch }))]);
    let params = BatchOrderParams {
        filters: country("DE"),
        period: 7,
        price: "12.00".into(),
        count: 3,
    };
    assert_eq!(
        js(&client.sale().batch_order(&params).await.unwrap()),
        batch
    );
    assert_eq!(fake.last().path(), "v1/sale/batchOrder");
    assert_eq!(
        fake.last().body,
        Some(
            json!({ "filters": { "geo_country": ["DE"] }, "period": 7, "price": "12.00", "count": 3 })
        )
    );
}

#[tokio::test]
async fn subscribe_posts() {
    let sub = json!({ "id": 2, "user_id": 1, "email": "me@example.com", "filters": sale_filters(), "period": null, "check_at": null, "satisfied_at": null, "created_at": "x", "updated_at": "x" });
    let (client, fake) = client(vec![status(201, json!({ "data": sub }))]);
    let params = SubscribeParams {
        filters: country("DE"),
        period: None,
        email: "me@example.com".into(),
    };
    assert_eq!(js(&client.sale().subscribe(&params).await.unwrap()), sub);
    assert_eq!(fake.last().path(), "v1/sale/order/subscriptions");
    assert_eq!(
        fake.last().body,
        Some(json!({ "filters": { "geo_country": ["DE"] }, "email": "me@example.com" }))
    );
}

#[tokio::test]
async fn deferred_orders_with_status_and_recent() {
    let (client, fake) = client(vec![
        ok(fixture("get_api_v1_deferred-orders_200")),
        ok(json!({ "data": [] })),
    ]);
    let params = DeferredOrdersParams::default();
    assert!(
        client
            .sale()
            .deferred_orders(&params)
            .await
            .unwrap()
            .is_empty()
    );
    let params = DeferredOrdersParams {
        status: Some(DeferredOrderStatus::Pending),
        recent: Some(true),
    };
    client.sale().deferred_orders(&params).await.unwrap();
    let calls = fake.calls();
    assert_eq!(calls[0].path(), "v1/deferred-orders");
    assert_eq!(calls[0].query(), q(&[]));
    assert_eq!(
        calls[1].query(),
        q(&[("status", "pending"), ("recent", "1")])
    );
}

#[tokio::test]
async fn create_deferred_order_posts() {
    let deferred = json!({
        "id": 3, "user_id": 1, "payment_order_id": null, "shop_user_id": null, "proxy_id": null,
        "filters": sale_filters(), "period": 1, "price": "2.50", "test_allow_real": false,
        "status": "new", "order_id": null, "created_at": "x", "updated_at": "x",
    });
    let (client, fake) = client(vec![status(201, json!({ "data": deferred }))]);
    let params = SaleOrderParams {
        period: 1,
        price: "2.50".into(),
        ..SaleOrderParams::default()
    };
    let created = client.sale().create_deferred_order(&params).await.unwrap();
    assert_eq!(created.status, DeferredOrderStatus::New);
    assert_eq!(js(&created), deferred);
    assert_eq!(fake.last().method, Method::Post);
    assert_eq!(fake.last().path(), "v1/deferred-orders");
    assert_eq!(
        fake.last().body,
        Some(json!({ "period": 1, "price": "2.50" }))
    );
}
