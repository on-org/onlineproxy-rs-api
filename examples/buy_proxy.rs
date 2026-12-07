//! Buy the cheapest one-day proxy of a country and rotate its IP.
//!
//! `ONLINEPROXY_KEY=... cargo run --example buy_proxy -- DE`

use onlineproxy_rs_api::Client;
use onlineproxy_rs_api::types::{OrderProxyParams, ProxyFilter};

#[tokio::main]
async fn main() -> onlineproxy_rs_api::Result<()> {
    let key = std::env::var("ONLINEPROXY_KEY").expect("set ONLINEPROXY_KEY");
    let country = std::env::args().nth(1).unwrap_or_else(|| "DE".into());

    let client = Client::new(key)?;
    println!("balance: {} USD", client.client().balance().await?.balance);

    let filters = ProxyFilter {
        geo_country: vec![country],
        ..ProxyFilter::default()
    };
    let tariffs = client.client().tariffs(&filters).await?;
    let Some(tariff) = tariffs.iter().find(|t| t.period == 1) else {
        println!("nothing on sale");
        return Ok(());
    };
    let params = OrderProxyParams {
        filters,
        period: tariff.period,
        price: tariff.price.clone(),
    };
    let proxy = client.client().order(&params).await?;
    println!("{}://{}:{}", proxy.protocol, proxy.host, proxy.port);

    if let Some(url) = &proxy.rotate_ip_url {
        client.client().rotate(url).await?;
        println!("IP rotation queued");
    }
    Ok(())
}
