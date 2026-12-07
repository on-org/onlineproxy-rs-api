//! `MockOnlineProxy::start()` (feature `mock`): the same fake served over real local HTTP, reached through
//! the default reqwest transports. No test sleeps: cooldowns move with `advance_clock`.

use onlineproxy_rs_api::mock::{MockOnlineProxy, MockOptions};
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter, UpdateProxyParams};
use onlineproxy_rs_api::{ApiErrorKind, Client, Error};

fn de() -> OrderProxyParams {
    OrderProxyParams {
        filters: ProxyFilter {
            geo_country: vec!["DE".into()],
            ..ProxyFilter::default()
        },
        period: 1,
        price: "2.50".into(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn proxy_lifecycle_over_http() {
    let mock = MockOnlineProxy::start().await;
    assert!(mock.base_url().starts_with("http://127.0.0.1:"));
    let client = mock.client().unwrap();

    let proxy = client.client().order(&de()).await.unwrap();
    assert_eq!(proxy.host, "proxy1.mock.invalid");
    assert_eq!(mock.balance(), "97.50");
    let params = UpdateProxyParams {
        rotate_ip_freq: Some(5),
        ..UpdateProxyParams::default()
    };
    let updated = client
        .client()
        .update_proxy(proxy.id, &params)
        .await
        .unwrap();
    assert_eq!(updated.rotate_ip_freq, 5);
    client
        .client()
        .set_fingerprint(proxy.id, Some("Linux"))
        .await
        .unwrap();

    let url = proxy.rotate_ip_url.unwrap();
    client.client().rotate(&url).await.unwrap();
    let error = client.client().rotate(&url).await.unwrap_err();
    assert_eq!(error.api().unwrap().retry_after, Some(120));
    mock.advance_clock(120);
    client.client().rotate(&url).await.unwrap();

    let vpn = client.orders().vpn_config(proxy.id).await.unwrap();
    assert_eq!(vpn.content_type, "text/plain");
    assert_eq!(vpn.filename.as_deref(), Some("config.ovpn"));

    mock.fail_next_transport(502);
    assert!(matches!(
        client.client().balance().await.unwrap_err(),
        Error::Transport {
            status: Some(502),
            ..
        }
    ));
}

#[tokio::test(flavor = "multi_thread")]
async fn auth_and_public_routes_over_http() {
    let mock = MockOnlineProxy::start_with(MockOptions {
        api_key: "secret".into(),
        ..MockOptions::default()
    })
    .await;
    let keyless = Client::builder().base_url(mock.base_url()).build().unwrap();
    let error = keyless.client().balance().await.unwrap_err();
    assert_eq!(error.kind(), Some(ApiErrorKind::Auth));
    assert_eq!(keyless.sale().countries().await.unwrap(), vec!["DE", "US"]);
    assert_eq!(mock.requests().last().unwrap().path, "v1/sale/countries");
    assert_eq!(
        mock.client()
            .unwrap()
            .client()
            .balance()
            .await
            .unwrap()
            .balance,
        "100.00"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn blocking_client_over_http() {
    let mock = MockOnlineProxy::start().await;
    let builder = mock.builder();
    let id = tokio::task::spawn_blocking(move || {
        let client = builder.build_blocking().unwrap();
        let proxy = client.client().order(&de()).unwrap();
        client.orders().rotate(proxy.id).unwrap();
        proxy.id
    })
    .await
    .unwrap();
    assert_eq!(mock.orders()[0].id, id);
}
