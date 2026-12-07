---
title: Account
description: Money and bonus balances, purchase check, rental periods and the service fee — client.account().
navigation:
  order: 4
---

All methods can fail with `ApiErrorKind::Auth`, `Banned`, `RateLimit` and `Error::Transport`.

## payment

Money and bonus balances.

```rust
pub async fn payment(&self) -> Result<Balances> // { payment: Option<Payment>, bonus: Option<Bonus> }
```

`Payment`: `{ id, id_user, spent, income_usd, income_now, created_at, updated_at, balance }` — the amounts are JSON **numbers** here (`f64`), unlike everywhere else. `Bonus`: `{ id, user_id, balance, created_at, updated_at }` with `balance` a decimal string; `None` until the first bonus. For the money balance as a string use [`client.client().balance()`](/client#balance).

```rust
let balances = client.account().payment().await?;
```

## check_balance

Whether the balances cover `count` proxies at `price` each, and how the payment would be split (bonus balance first).

```rust
pub async fn check_balance(&self, price: &str, count: u32) -> Result<BalanceCheck>
```

`price` is the price of one proxy, USD; `count` 1–10. `BalanceCheck`: `{ enough, lack, bonus_usage, bonus_left, bonus_credit, balance_usage, balance_left }`, amounts as decimal strings.

```rust
let check = client.account().check_balance("2.50", 3).await?;
println!("enough: {}, lack {}", check.enough, check.lack);
```

Errors: `Validation`, `Other` with status 200 for a billing error (`Payment not found!`).

## periods

Rental periods in days. Deprecated by the server: prefer [`sale().pools()`](/sale#pools).

```rust
pub async fn periods(&self) -> Result<Vec<u32>>
```

```rust
let periods = client.account().periods().await?; // [1, 7, 14, 30]
```

## fee

The service fee included in catalog prices: `percent` of the price, at least `min`. Purchases below `min` are refused.

```rust
pub async fn fee(&self) -> Result<Fee> // { percent: f64, min: String }
```

```rust
let fee = client.account().fee().await?;
```
