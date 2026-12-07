//! Sans-IO core shared by the async and blocking clients: request encoding and response handling.
//!
//! A section method is a [`Call`]: the request to send plus a `finish` function that turns the response
//! into the result. The clients only move bytes between [`Core::http_request`], their transport and
//! `finish`.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::error::{ApiError, ApiErrorKind, Error, Result, reason};
use crate::transport::{HttpRequest, HttpResponse, Method};
use crate::types::ProxyFilter;

/// Default API root; the client appends `client/v1/…` or `v1/…`.
pub const DEFAULT_BASE_URL: &str = "https://onlineproxy.io/api/";
/// Default per-request timeout.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
/// `User-Agent` of every request.
pub const USER_AGENT: &str = concat!("onlineproxy-rs-api/", env!("CARGO_PKG_VERSION"));

/// Immutable client settings; built once by [`ClientBuilder`](crate::ClientBuilder).
#[derive(Debug, Clone)]
pub(crate) struct Core {
    pub(crate) api_key: Option<String>,
    pub(crate) base: reqwest::Url,
    pub(crate) lang: Option<String>,
    pub(crate) timeout: Duration,
}

impl Core {
    pub(crate) fn http_request(&self, request: &Request) -> HttpRequest {
        // Paths are relative (`client/v1/balance`, `v1/orders/5`): join cannot fail.
        let mut url = self
            .base
            .join(&request.path)
            .unwrap_or_else(|_| self.base.clone());
        let mut query: Vec<(&str, &str)> = request
            .query
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        if let Some(lang) = &self.lang {
            query.push(("lang", lang));
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }

        let mut headers = vec![
            ("Accept".to_string(), "application/json".to_string()),
            ("User-Agent".to_string(), USER_AGENT.to_string()),
        ];
        if let (true, Some(key)) = (request.auth, &self.api_key) {
            headers.push(("Authorization".to_string(), format!("Bearer {key}")));
        }
        let body = request.body.as_ref().map(|b| {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
            b.to_string()
        });

        HttpRequest {
            method: request.method,
            url: url.into(),
            headers,
            body,
            timeout: self.timeout,
        }
    }
}

/// One API request before encoding. Unset and empty values are never added.
#[derive(Debug, Clone)]
pub(crate) struct Request {
    method: Method,
    path: String,
    query: Vec<(String, String)>,
    body: Option<Value>,
    auth: bool,
}

impl Request {
    fn new(method: Method, path: impl Into<String>, body: Option<Value>) -> Self {
        Self {
            method,
            path: path.into(),
            query: Vec::new(),
            body,
            auth: true,
        }
    }

    /// GET `<base><path>`.
    pub(crate) fn get(path: impl Into<String>) -> Self {
        Self::new(Method::Get, path, None)
    }

    /// POST `<base><path>`, with a JSON body when `body` is not `None`.
    pub(crate) fn post(path: impl Into<String>, body: Option<Value>) -> Self {
        Self::new(Method::Post, path, body)
    }

    /// PUT `<base><path>` with a JSON body.
    pub(crate) fn put(path: impl Into<String>, body: Value) -> Self {
        Self::new(Method::Put, path, Some(body))
    }

    /// Send no bearer token (`rotate`, `sale/catalog`, `sale/countries`).
    pub(crate) fn anonymous(mut self) -> Self {
        self.auth = false;
        self
    }

    /// Query parameter; an empty value is omitted.
    pub(crate) fn arg(mut self, key: impl Into<String>, value: impl Display) -> Self {
        let value = value.to_string();
        if !value.is_empty() {
            self.query.push((key.into(), value));
        }
        self
    }

    /// Optional query parameter.
    pub(crate) fn opt(self, key: &str, value: Option<impl Display>) -> Self {
        match value {
            Some(v) => self.arg(key, v),
            None => self,
        }
    }

    /// Optional boolean query parameter, sent as `1`/`0`.
    pub(crate) fn flag(self, key: &str, value: Option<bool>) -> Self {
        self.opt(key, value.map(u8::from))
    }

    /// List as `key[]=a&key[]=b`; an empty list is omitted.
    fn list<T: Display>(mut self, key: &str, values: &[T]) -> Self {
        for value in values {
            self = self.arg(format!("{key}[]"), value);
        }
        self
    }

    /// The lists of `filter` (`geo_country[]`, …), or `prefix[geo_country][]` with a prefix.
    /// `city_rotation` is not sent: the methods that take it add it themselves.
    pub(crate) fn filter(self, prefix: Option<&str>, filter: &ProxyFilter) -> Self {
        let key = |k: &str| match prefix {
            Some(p) => format!("{p}[{k}]"),
            None => k.to_string(),
        };
        self.list(&key("geo_country"), &filter.geo_country)
            .list(&key("geo_region"), &filter.geo_region)
            .list(&key("geo_city"), &filter.geo_city)
            .list(&key("geo_operator"), &filter.geo_operator)
            .list(&key("type"), &filter.r#type)
            .list(&key("protocol"), &filter.protocol)
    }
}

/// A request plus what to make of its answer.
pub(crate) struct Call<T> {
    pub(crate) request: Request,
    pub(crate) finish: Box<dyn FnOnce(HttpResponse) -> Result<T> + Send>,
}

impl<T: 'static> Call<T> {
    /// The answer goes through `finish` as is (`vpn-config`).
    pub(crate) fn raw(
        request: Request,
        finish: impl FnOnce(HttpResponse) -> Result<T> + Send + 'static,
    ) -> Self {
        Self {
            request,
            finish: Box::new(finish),
        }
    }

    /// The JSON answer through [`parse_response`], then `finish`.
    pub(crate) fn new(
        request: Request,
        finish: impl FnOnce(Value) -> Result<T> + Send + 'static,
    ) -> Self {
        Self::raw(request, |response| finish(parse_response(response)?))
    }
}

impl<T: DeserializeOwned + 'static> Call<T> {
    /// The JSON answer decoded as `T`.
    pub(crate) fn json(request: Request) -> Self {
        Self::new(request, decode)
    }

    /// `data` of a `{data: …}` answer decoded as `T`.
    pub(crate) fn data(request: Request) -> Self {
        Self::new(request, |mut value| match value.get_mut("data") {
            Some(data) => decode(data.take()),
            None => Err(Error::Decode("missing data".into())),
        })
    }
}

impl Call<()> {
    /// Success without a result (202 with a message, 204).
    pub(crate) fn unit(request: Request) -> Self {
        Self::new(request, |_| Ok(()))
    }
}

/// The one response function: a non-JSON body is a transport error, a non-2xx JSON answer an
/// [`ApiError`] by status, a 2xx `{"error": "..."}` (billing quirk) an [`ApiError`] too. `204` is `null`.
pub(crate) fn parse_response(response: HttpResponse) -> Result<Value> {
    if response.status == 204 {
        return Ok(Value::Null);
    }
    let data = parse_json(&response)?;
    if !(200..300).contains(&response.status) {
        return Err(api_error(&response, data).into());
    }
    if let Value::Object(map) = &data {
        if let Some(Value::String(error)) = map.get("error") {
            if map.keys().all(|k| k == "error" || k == "message") {
                return Err(ApiError {
                    kind: ApiErrorKind::Other,
                    status: response.status,
                    message: error.clone(),
                    errors: BTreeMap::new(),
                    body: data.clone(),
                    retry_after: None,
                }
                .into());
            }
        }
    }
    Ok(data)
}

/// The body as JSON, else a transport error with the status and a body excerpt.
pub(crate) fn parse_json(response: &HttpResponse) -> Result<Value> {
    serde_json::from_slice(&response.body).map_err(|_| {
        Error::transport(
            format!("HTTP {}: response is not JSON", response.status),
            Some(response.status),
            &response.body,
        )
    })
}

/// A non-2xx JSON answer → the [`ApiError`] of its status.
pub(crate) fn api_error(response: &HttpResponse, body: Value) -> ApiError {
    let status = response.status;
    let message = match body.get("message") {
        Some(Value::String(m)) if !m.is_empty() => m.clone(),
        _ => reason(status),
    };
    let errors = body
        .get("errors")
        .and_then(|e| serde_json::from_value(e.clone()).ok())
        .unwrap_or_default();
    let kind = ApiErrorKind::from_status(status);
    let retry_after = match kind {
        ApiErrorKind::RateLimit => response
            .header("retry-after")
            .and_then(|v| v.trim().parse().ok()),
        _ => None,
    };
    ApiError {
        kind,
        status,
        message,
        errors,
        body,
        retry_after,
    }
}

/// Deserialize a parsed answer into a wire type.
pub(crate) fn decode<T: DeserializeOwned>(value: Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| Error::Decode(e.to_string()))
}

/// `filters` of a JSON body: the non-empty lists and `city_rotation` when set; `None` when nothing is set.
pub(crate) fn body_filters(filter: &ProxyFilter) -> Option<Value> {
    fn list<T: serde::Serialize>(map: &mut Map<String, Value>, key: &str, values: &[T]) {
        if !values.is_empty() {
            map.insert(key.into(), serde_json::json!(values));
        }
    }
    let mut map = Map::new();
    list(&mut map, "geo_country", &filter.geo_country);
    list(&mut map, "geo_region", &filter.geo_region);
    list(&mut map, "geo_city", &filter.geo_city);
    list(&mut map, "geo_operator", &filter.geo_operator);
    list(&mut map, "type", &filter.r#type);
    list(&mut map, "protocol", &filter.protocol);
    if let Some(rotation) = filter.city_rotation {
        map.insert("city_rotation".into(), Value::Bool(rotation));
    }
    (!map.is_empty()).then_some(Value::Object(map))
}

/// A JSON object of the fields that are `Some` (`None` is omitted, `Some(Value::Null)` sent as `null`).
pub(crate) fn object(fields: Vec<(&str, Option<Value>)>) -> Value {
    Value::Object(
        fields
            .into_iter()
            .filter_map(|(k, v)| v.map(|v| (k.to_string(), v)))
            .collect(),
    )
}
