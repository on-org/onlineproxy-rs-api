//! Balances and configuration (`v1/user`, `v1/config`): `client.account()`.

use crate::types::{BalanceCheck, Balances, Fee};
use crate::wire::{Call, Request};

/// Balances and configuration. Get it with `client.account()`.
#[derive(Debug, Clone, Copy)]
pub struct Account<'a, C>(pub(crate) &'a C);

section_methods!(Account {
    /// Money and bonus balances. The money amounts are JSON numbers here.
    fn payment() -> Balances;

    /// Whether the balances cover `count` proxies at `price` each, and how the payment would be split.
    fn check_balance(price: &str, count: u32) -> BalanceCheck;

    /// Rental periods, days (deprecated by the server; prefer `sale().pools`).
    fn periods() -> Vec<u32>;

    /// Service fee included in catalog prices.
    fn fee() -> Fee;
});

fn payment() -> Call<Balances> {
    Call::data(Request::get("v1/user/payment"))
}

fn check_balance(price: &str, count: u32) -> Call<BalanceCheck> {
    Call::data(
        Request::get("v1/user/payment/check-balance")
            .arg("price", price)
            .arg("count", count),
    )
}

fn periods() -> Call<Vec<u32>> {
    Call::data(Request::get("v1/config/periods"))
}

fn fee() -> Call<Fee> {
    Call::data(Request::get("v1/config/fee"))
}
