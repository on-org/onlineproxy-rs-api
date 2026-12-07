# Changelog

## [0.1.0]

First release, ported from the structure of `onlinesim-rs-api`.

### Added

- `Client` (async, `reqwest`) and `blocking::Client` (feature `blocking`) with the same sections and methods, built by one `ClientBuilder` (`api_key`, `base_url`, `lang`, `timeout`, injectable `Transport` / `BlockingTransport`).
- `client.client()` (Client API): `balance`, `filters`, `tariffs`, `order`, `proxies`, `proxy`, `update_proxy`, `rotate_city`, `fingerprint_profiles`, `set_fingerprint`, `rotate`.
- `client.sale()`: `catalog`, `countries`, `pools`, `offer`, `order_many`, `batch_order`, `subscribe`, `deferred_orders`, `create_deferred_order`.
- `client.orders()`: `list`, `update`, `rotate`, `credentials`, `external_ip`, `vpn_config`, `change_protocol`, `recover`, `recovery`, `feedback`.
- `client.account()`: `payment`, `check_balance`, `periods`, `fee`.
- Typed models after the OpenAPI specs; money stays a decimal `String`. Lists the server sends as objects with numeric keys become `Vec`s.
- One error type: `Error::Api(ApiError)` with `ApiErrorKind` by HTTP status (`Auth`, `Banned`, `NotFound`, `Validation`, `RateLimit` with `retry_after`, `Other`), plus `Transport`, `Decode`, `Config`. HTTP 200 `{"error": …}` billing answers are `ApiError`s.
- `mock::MockOnlineProxy` (feature `mock-transport`): an in-process, deterministic fake of the API for tests (balance, offers, orders, cooldowns on a mock clock, `fail_next*`, request log). Feature `mock` adds `MockOnlineProxy::start()`, the same fake over local HTTP.
