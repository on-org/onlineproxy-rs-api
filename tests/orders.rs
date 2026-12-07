//! `client.orders()` through a fake transport with the captures as answers.

mod common;

use common::{Reply, client, fixture, js, ok, q, status};
use onlineproxy_rs_api::types::{FeedbackParams, OrdersListParams, Protocol, UpdateOrderParams};
use onlineproxy_rs_api::{ApiErrorKind, Client, HttpResponse, Method};
use serde_json::{Value, json};

fn recovery() -> Value {
    json!({
        "id": 7, "order_id": 3122, "replace_allowed": false, "state": "new", "precheck": null, "reboot": null,
        "postcheck": null, "replace": null, "replace_changes": null, "status": null, "ticket_id": null,
        "available_in": 0, "created_at": "2026-12-07T11:59:44.000000Z", "updated_at": "2026-12-07T11:59:44.000000Z",
    })
}

#[tokio::test]
async fn list_returns_the_whole_paginator() {
    let body = fixture("get_api_v1_orders_buyer_200");
    let (client, fake) = client(vec![ok(body.clone()), ok(body.clone())]);
    let page = client
        .orders()
        .list(&OrdersListParams::default())
        .await
        .unwrap();
    assert_eq!(js(&page), body);
    assert_eq!(page.data[0].order.id, 3122);
    assert_eq!(page.data[0].proxy.id, 17836);
    assert_eq!(page.data[0].proxy.hostname, None);
    assert_eq!(page.data[0].cashback, None);
    assert_eq!(page.links.next, None);
    assert_eq!(fake.calls()[0].path(), "v1/orders/buyer");
    let params = OrdersListParams {
        from: Some("2026-12-01T00:00:00Z".into()),
        to: Some("2026-12-31T00:00:00Z".into()),
        page: Some(2),
    };
    client.orders().list(&params).await.unwrap();
    let queries: Vec<_> = fake.calls().iter().map(|c| c.query()).collect();
    assert_eq!(
        queries,
        vec![
            q(&[]),
            q(&[
                ("from", "2026-12-01T00:00:00Z"),
                ("to", "2026-12-31T00:00:00Z"),
                ("page", "2"),
            ])
        ]
    );
}

#[tokio::test]
async fn update_puts_prolong_period_null_is_sent() {
    let body = fixture("put_api_v1_orders_order_flow_200");
    let (client, fake) = client(vec![ok(body.clone()), ok(body.clone())]);
    let params = UpdateOrderParams {
        rotate_ip_freq: Some(5),
        rotate_city_freq: Some(0),
        prolong_period: Some(Some(7)),
    };
    let order = client.orders().update(3122, &params).await.unwrap();
    assert_eq!(js(&order), body["data"]);
    let calls = fake.calls();
    assert_eq!(calls[0].method, Method::Put);
    assert_eq!(calls[0].path(), "v1/orders/3122");
    assert_eq!(
        calls[0].body,
        Some(json!({ "rotate_ip_freq": 5, "rotate_city_freq": 0, "prolong_period": 7 }))
    );
    let params = UpdateOrderParams {
        prolong_period: Some(None),
        ..UpdateOrderParams::default()
    };
    client.orders().update(3122, &params).await.unwrap();
    assert_eq!(
        fake.calls()[1].body,
        Some(json!({ "prolong_period": null }))
    );
}

#[tokio::test]
async fn rotate_posts_returns_rotate_ip_available_in() {
    let (client, fake) = client(vec![status(
        202,
        fixture("post_api_v1_orders_order_rotate_flow_202"),
    )]);
    let rotation = client.orders().rotate(3122).await.unwrap();
    assert_eq!(rotation.rotate_ip_available_in, 60);
    assert_eq!(fake.last().method, Method::Post);
    assert_eq!(fake.last().path(), "v1/orders/3122/rotate");
}

#[tokio::test]
async fn credentials_unwrapped_404_is_not_found() {
    let (client, fake) = client(vec![
        ok(fixture("get_api_v1_orders_order_credentials_flow_200")),
        status(404, fixture("get_api_v1_orders_order_credentials_404")),
    ]);
    let credentials = client.orders().credentials(3122).await.unwrap();
    assert_eq!(
        js(&credentials),
        json!({ "protocol": "socks5", "host": "192.0.2.10", "port": 28630, "login": "user123", "password": "pass123" })
    );
    assert_eq!(fake.calls()[0].path(), "v1/orders/3122/credentials");
    let error = client.orders().credentials(1).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
}

#[tokio::test]
async fn external_ip() {
    let (client, fake) = client(vec![ok(json!({ "ip": "203.0.113.10" }))]);
    assert_eq!(
        client.orders().external_ip(3122).await.unwrap().ip,
        "203.0.113.10"
    );
    assert_eq!(fake.last().path(), "v1/orders/3122/external-ip");
}

#[tokio::test]
async fn vpn_config_content_type_file_name_and_bytes() {
    let (client, fake) = client(vec![Reply::Http(
        HttpResponse::new(200, "client\ndev tun\n")
            .with_header("Content-Type", "text/plain; charset=UTF-8")
            .with_header(
                "Content-Disposition",
                "attachment; filename=\"config.ovpn\"",
            ),
    )]);
    let file = client.orders().vpn_config(3122).await.unwrap();
    assert_eq!(fake.last().path(), "v1/orders/3122/vpn-config");
    assert_eq!(fake.last().header("Accept"), Some("application/json"));
    assert_eq!(file.content_type, "text/plain");
    assert_eq!(file.filename.as_deref(), Some("config.ovpn"));
    assert_eq!(file.bytes, b"client\ndev tun\n");
}

#[tokio::test]
async fn vpn_config_zip_byte_for_byte_json_error_maps_as_usual() {
    let zip = vec![0x50, 0x4b, 0x03, 0x04, 0xff, 0x00];
    let fake = common::Fake::new(vec![
        Reply::Http(
            HttpResponse::new(200, zip.clone())
                .with_header("content-type", "application/zip")
                .with_header(
                    "content-disposition",
                    "attachment; filename=\"ovpn-config.zip\"",
                ),
        ),
        status(404, fixture("get_api_v1_orders_order_vpn-config_404")),
    ]);
    let client = Client::builder()
        .api_key("k")
        .build_with(fake.clone())
        .unwrap();
    let file = client.orders().vpn_config(1).await.unwrap();
    assert_eq!(file.content_type, "application/zip");
    assert_eq!(file.filename.as_deref(), Some("ovpn-config.zip"));
    assert_eq!(file.bytes, zip);
    let error = client.orders().vpn_config(2).await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::NotFound));
    assert_eq!(error.api().unwrap().message, "Order not found.");
}

#[tokio::test]
async fn change_protocol_posts() {
    let change = json!({ "id": 1, "order_id": 3122, "changes": { "protocol": { "from": "socks5", "to": "http" } }, "created_at": "x", "updated_at": "x" });
    let (client, fake) = client(vec![status(201, json!({ "data": change }))]);
    let result = client
        .orders()
        .change_protocol(3122, Protocol::Http)
        .await
        .unwrap();
    assert_eq!(result.changes.protocol.unwrap().to, Protocol::Http);
    assert_eq!(fake.last().path(), "v1/orders/3122/protocol-change");
    assert_eq!(fake.last().body, Some(json!({ "protocol": "http" })));
}

#[tokio::test]
async fn recover_posts() {
    let (client, fake) = client(vec![status(201, json!({ "data": recovery() }))]);
    let result = client.orders().recover(3122, false).await.unwrap();
    assert_eq!(js(&result), recovery());
    assert_eq!(fake.last().path(), "v1/orders/3122/recover");
    assert_eq!(fake.last().body, Some(json!({ "replace_allowed": false })));
}

#[tokio::test]
async fn recovery_gets_replace_changes_empty_array() {
    let mut replaced = recovery();
    replaced["replace_changes"] = json!([]);
    let (client, fake) = client(vec![
        ok(json!({ "data": recovery() })),
        ok(json!({ "data": replaced })),
    ]);
    assert_eq!(js(&client.orders().recovery(7).await.unwrap()), recovery());
    assert_eq!(fake.calls()[0].method, Method::Get);
    assert_eq!(fake.calls()[0].path(), "v1/proxy-recoveries/7");
    let changes = client
        .orders()
        .recovery(7)
        .await
        .unwrap()
        .replace_changes
        .unwrap();
    assert_eq!(changes, Default::default());
}

#[tokio::test]
async fn feedback_posts_422_from_the_capture() {
    let fb = json!({ "id": 1, "order_id": 3122, "rating": true, "review": "Works fine", "created_at": "x", "updated_at": "x" });
    let (client, fake) = client(vec![
        status(201, json!({ "data": fb })),
        status(422, fixture("post_api_v1_orders_order_feedback_flow_422")),
    ]);
    let params = FeedbackParams {
        rating: Some(true),
        review: Some("Works fine".into()),
    };
    assert_eq!(
        js(&client.orders().feedback(3122, &params).await.unwrap()),
        fb
    );
    assert_eq!(fake.calls()[0].path(), "v1/orders/3122/feedback");
    assert_eq!(
        fake.calls()[0].body,
        Some(json!({ "rating": true, "review": "Works fine" }))
    );
    let error = client
        .orders()
        .feedback(3122, &FeedbackParams::default())
        .await
        .unwrap_err();
    assert_eq!(
        error.api().unwrap().errors["rating"],
        vec!["The rating field must be true or false."]
    );
    assert_eq!(fake.calls()[1].body, Some(json!({})));
}
