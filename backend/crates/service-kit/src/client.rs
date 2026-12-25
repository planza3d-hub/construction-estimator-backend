//! Calls from one service to another. Errors come back as the same
//! [`ApiError`] the other service returned, so messages reach the user intact.

use std::time::Duration;

use axum::http::StatusCode;
use reqwest::{Client, Method, RequestBuilder};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::auth::INTERNAL_HEADER;
use crate::{ApiError, ApiResult, Keys, env_or};

#[derive(Clone)]
pub struct ServiceClient {
    name: &'static str,
    base: String,
    http: Client,
    keys: Keys,
}

impl ServiceClient {
    /// `url_key` is the environment variable holding the base URL.
    pub fn new(name: &'static str, url_key: &str, default_url: &str, keys: &Keys) -> anyhow::Result<Self> {
        let http = Client::builder().connect_timeout(Duration::from_secs(3)).timeout(Duration::from_secs(180)).no_proxy().build()?;
        Ok(Self { name, base: env_or(url_key, default_url).trim_end_matches('/').to_string(), http, keys: keys.clone() })
    }

    /// A request carrying the internal key.
    pub fn internal(&self, method: Method, path: &str) -> RequestBuilder {
        self.http.request(method, format!("{}{path}", self.base)).header(INTERNAL_HEADER, &*self.keys.internal)
    }

    /// GET a public endpoint as the signed-in user, so their permissions apply.
    pub async fn get_as<T: DeserializeOwned>(&self, token: &str, path: &str) -> ApiResult<T> {
        self.send(self.http.get(format!("{}{path}", self.base)).bearer_auth(token)).await
    }

    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &impl Serialize) -> ApiResult<T> {
        self.send(self.internal(Method::POST, path).json(body)).await
    }

    pub async fn send<T: DeserializeOwned>(&self, req: RequestBuilder) -> ApiResult<T> {
        let res = req.send().await.map_err(|e| {
            tracing::error!(service = self.name, error = %e, "service call failed");
            ApiError::unavailable(self.name)
        })?;
        let status = res.status();
        let bytes = res.bytes().await.map_err(ApiError::internal)?;
        if status.is_success() {
            return serde_json::from_slice(&bytes).map_err(|e| ApiError::internal(format!("unexpected reply from {}: {e}", self.name)));
        }
        Err(decode_error(self.name, status, &bytes))
    }
}

fn decode_error(service: &str, status: StatusCode, body: &[u8]) -> ApiError {
    let v: Value = serde_json::from_slice(body).unwrap_or_default();
    let err = &v["error"];
    match (err["code"].as_str(), err["message"].as_str()) {
        (Some(code), Some(message)) => ApiError::new(status, code.to_string(), message).with_details(err["details"].clone()),
        _ => ApiError::internal(format!("{service} answered {status}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_pass_through() {
        let e = decode_error("cad", StatusCode::UNPROCESSABLE_ENTITY, br#"{"error":{"code":"dwg_not_enabled","message":"Use DXF","details":{"a":1}}}"#);
        assert_eq!((e.status.as_u16(), &*e.code, e.message.as_str()), (422, "dwg_not_enabled", "Use DXF"));
        assert_eq!(e.details["a"], 1);
        assert_eq!(decode_error("cad", StatusCode::BAD_GATEWAY, b"oops").status.as_u16(), 500);
    }
}
