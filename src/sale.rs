//! Catalog and purchases (`v1/sale`, `v1/deferred-orders`): `client.sale()`.

use serde_json::{Value, json};

use crate::types::{
    BatchOrder, BatchOrderParams, CatalogItem, DeferredOrder, DeferredOrdersParams, Offer,
    OfferParams, Order, Pool, PoolsParams, ProxyFilter, SaleOrderParams, SubscribeParams,
    Subscription,
};
use crate::wire::{Call, Request, body_filters, object};

/// Catalog and purchases. Get it with `client.sale()`.
#[derive(Debug, Clone, Copy)]
pub struct Sale<'a, C>(pub(crate) &'a C);

section_methods!(Sale {
    /// Public price overview per country (no token needed).
    fn catalog() -> Vec<CatalogItem>;

    /// Country codes enabled for the catalog, sorted (no token needed). Not a list of countries in stock.
    fn countries() -> Vec<String>;

    /// Sale pools: one item per period, country, type and price, with the stock at that price.
    fn pools(filter: &ProxyFilter, params: &PoolsParams) -> Vec<Pool>;

    /// What `count` purchases of the pool (`type`, `period`, `price`) would get.
    fn offer(params: &OfferParams) -> Offer;

    /// Buys one proxy from the pool with this `period` and `price` (bonus balance first, then money).
    /// Showcase purchase: `proxy_id` with `referrer_shop_id`. HTTP 400 `Insufficient funds.` /
    /// `No proxies available to order`. (The name is kept for parity with the other SDKs.)
    fn order_many(params: &SaleOrderParams) -> Order;

    /// Queues the purchase of `count` (2–10) proxies from one pool; bought by a background job.
    fn batch_order(params: &BatchOrderParams) -> BatchOrder;

    /// E-mail notification once matching proxies are in stock. An identical open subscription is
    /// returned as is.
    fn subscribe(params: &SubscribeParams) -> Subscription;

    /// Your deferred orders (not paginated).
    fn deferred_orders(params: &DeferredOrdersParams) -> Vec<DeferredOrder>;

    /// Saves a purchase to run after a balance top-up that references it. No debit now.
    fn create_deferred_order(params: &SaleOrderParams) -> DeferredOrder;
});

fn catalog() -> Call<Vec<CatalogItem>> {
    Call::json(Request::get("v1/sale/catalog").anonymous())
}

fn countries() -> Call<Vec<String>> {
    Call::data(Request::get("v1/sale/countries").anonymous())
}

fn pools(filter: &ProxyFilter, params: &PoolsParams) -> Call<Vec<Pool>> {
    Call::data(
        Request::get("v1/sale/pools")
            .filter(None, filter)
            .opt("period", params.period)
            .flag("city_rotation", params.city_rotation),
    )
}

fn offer(params: &OfferParams) -> Call<Offer> {
    Call::json(
        Request::get("v1/sale/offer")
            .filter(
                Some("filters"),
                &ProxyFilter {
                    r#type: Vec::new(),
                    ..params.filters.clone()
                },
            )
            .flag("filters[city_rotation]", params.filters.city_rotation)
            .arg("filters[type]", params.r#type)
            .arg("period", params.period)
            .arg("price", &params.price)
            .arg("count", params.count),
    )
}

/// Body of `sale/order` and `deferred-orders`.
fn sale_body(params: &SaleOrderParams) -> Value {
    object(vec![
        ("filters", body_filters(&params.filters)),
        ("period", Some(json!(params.period))),
        ("price", Some(json!(params.price))),
        ("proxy_id", params.proxy_id.map(Value::from)),
        ("referrer_shop_id", params.referrer_shop_id.clone().map(Value::from)),
    ])
}

fn order_many(params: &SaleOrderParams) -> Call<Order> {
    Call::data(Request::post("v1/sale/order", Some(sale_body(params))))
}

fn batch_order(params: &BatchOrderParams) -> Call<BatchOrder> {
    let body = object(vec![
        ("filters", body_filters(&params.filters)),
        ("period", Some(json!(params.period))),
        ("price", Some(json!(params.price))),
        ("count", Some(json!(params.count))),
    ]);
    Call::data(Request::post("v1/sale/batchOrder", Some(body)))
}

fn subscribe(params: &SubscribeParams) -> Call<Subscription> {
    let body = object(vec![
        ("filters", body_filters(&params.filters)),
        ("period", params.period.map(Value::from)),
        ("email", Some(json!(params.email))),
    ]);
    Call::data(Request::post("v1/sale/order/subscriptions", Some(body)))
}

fn deferred_orders(params: &DeferredOrdersParams) -> Call<Vec<DeferredOrder>> {
    Call::data(
        Request::get("v1/deferred-orders")
            .opt("status", params.status)
            .flag("recent", params.recent),
    )
}

fn create_deferred_order(params: &SaleOrderParams) -> Call<DeferredOrder> {
    Call::data(Request::post("v1/deferred-orders", Some(sale_body(params))))
}
