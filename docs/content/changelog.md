---
title: Changelog
description: Release notes of onlineproxy-rs-api.
navigation:
  order: 6
---

The full history is in [CHANGELOG.md](https://github.com/on-org/onlineproxy-rs-api/blob/main/CHANGELOG.md).

## 0.1.0

First release.

- `Client` (async) and `blocking::Client` (feature `blocking`) with the same four sections: `client.client()` (Client API), `client.sale()`, `client.orders()`, `client.account()` — the whole buyer API.
- Money stays a decimal `String`; types follow the OpenAPI specs.
- One error type with `ApiErrorKind` by HTTP status (`Auth`, `Banned`, `NotFound`, `Validation`, `RateLimit` with `retry_after`, `Other`), plus `Transport`, `Decode`, `Config`.
- `MockOnlineProxy`, an offline fake of the API for your tests — see [Testing](/testing).
