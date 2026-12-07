//! Lenient serde helpers for server quirks: PHP lists sent as objects with numeric keys, PHP empty
//! objects sent as `[]`.

use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// A list that may arrive as an object with numeric keys (`{"0":"RU","2":"BG"}`): its values, in key
/// order. `null` is empty.
pub(crate) fn listish<'de, D, T>(d: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let items = match Value::deserialize(d)? {
        Value::Array(items) => items,
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            // serde_json's map is sorted as strings ("10" < "2"): restore the numeric order.
            entries.sort_by_key(|(k, _)| k.parse::<u64>().unwrap_or(u64::MAX));
            entries.into_iter().map(|(_, v)| v).collect()
        }
        Value::Null => Vec::new(),
        other => return Err(D::Error::custom(format!("expected a list, got {other}"))),
    };
    items
        .into_iter()
        .map(|v| serde_json::from_value(v).map_err(D::Error::custom))
        .collect()
}

/// An object that PHP sends as `[]` when empty: `null` is `None`, `[]` the default value.
pub(crate) fn php_object<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    match Value::deserialize(d)? {
        Value::Null => Ok(None),
        Value::Array(items) if items.is_empty() => Ok(Some(T::default())),
        other => serde_json::from_value(other)
            .map(Some)
            .map_err(D::Error::custom),
    }
}
