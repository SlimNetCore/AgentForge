//! Helpers HTTP partagés par les clients REST.

use reqwest::RequestBuilder;
use serde_json::Value;

use crate::error::{ConnectorError, ConnectorResult};

/// Envoie la requête, vérifie le statut et renvoie le corps JSON (`Null` si vide).
pub(crate) async fn send_json(rb: RequestBuilder) -> ConnectorResult<Value> {
    let resp = rb.send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(ConnectorError::Api { status: status.as_u16(), body: text });
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).map_err(|e| ConnectorError::BadResponse(e.to_string()))
}

pub(crate) async fn send_text(rb: RequestBuilder) -> ConnectorResult<String> {
    let resp = rb.send().await?;
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        return Err(ConnectorError::Api { status: status.as_u16(), body: text });
    }
    Ok(text)
}

/// Encodage pourcent d'un segment d'URL (ex. `group/project` -> `group%2Fproject`).
pub(crate) fn encode_segment(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub(crate) fn str_field(v: &Value, pointer: &str) -> ConnectorResult<String> {
    match v.pointer(pointer) {
        Some(Value::String(s)) => Ok(s.clone()),
        Some(Value::Number(n)) => Ok(n.to_string()),
        _ => Err(ConnectorError::BadResponse(format!("missing field {pointer}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_slash() {
        assert_eq!(encode_segment("grp/my proj"), "grp%2Fmy%20proj");
    }
}
