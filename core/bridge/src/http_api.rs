use crate::config;
use crate::handlers::handle_message_with_options;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::routing::post;
use axum::{Json, Router};
use edm_ipc::{AppReply, ExtensionMessage};
use edm_store::Store;
use std::io;
use std::sync::{Arc, Mutex};
use tower_http::cors::{AllowOrigin, CorsLayer};

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

fn validate_api_headers(headers: &HeaderMap) -> Result<(), (StatusCode, &'static str)> {
    // Security Guard 1: Exact loopback Host enforcement
    let host_ok = headers
        .get(axum::http::header::HOST)
        .and_then(|h| h.to_str().ok())
        .is_some_and(config::is_loopback_host);
    if !host_ok {
        return Err((StatusCode::FORBIDDEN, "Forbidden: Host must be loopback"));
    }

    // Security Guard 2: Require an allowlisted extension Origin (including stdio FORWARD_ORIGIN)
    let origin_ok = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|o| o.to_str().ok())
        .is_some_and(config::is_allowed_http_origin);
    if !origin_ok {
        return Err((
            StatusCode::FORBIDDEN,
            "Forbidden: Missing or untrusted Origin",
        ));
    }

    // Security Guard 3: Constant-time x-edm-token verification
    let expected_token = config::get_ws_token().ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "Service Unavailable: Auth token not initialized",
    ))?;
    let provided_token = headers
        .get("x-edm-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !constant_time_eq(provided_token.as_bytes(), expected_token.as_bytes()) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Unauthorized: Invalid or missing x-edm-token",
        ));
    }

    Ok(())
}

async fn handle_api_request(
    headers: HeaderMap,
    State(store): State<Arc<Mutex<Store>>>,
    Json(msg): Json<ExtensionMessage>,
) -> Result<Json<AppReply>, (StatusCode, &'static str)> {
    validate_api_headers(&headers)?;
    let reply = handle_message_with_options(msg, &store, true).await;
    Ok(Json(reply))
}

pub async fn serve(store: Arc<Mutex<Store>>) -> io::Result<()> {
    let app = Router::new()
        .route("/api", post(handle_api_request))
        .layer(
            CorsLayer::new()
                .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| {
                    origin.to_str().is_ok_and(config::is_allowed_http_origin)
                }))
                .allow_methods([Method::POST, Method::OPTIONS])
                .allow_headers([
                    axum::http::header::CONTENT_TYPE,
                    axum::http::header::HeaderName::from_static("x-edm-token"),
                ]),
        )
        .with_state(store);

    tracing::info!(
        "EDM Native Host HTTP Bridge listening on http://{}/api",
        config::HTTP_BRIDGE_ADDR
    );
    let listener = tokio::net::TcpListener::bind(config::HTTP_BRIDGE_ADDR).await?;
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_missing_or_untrusted_origin_and_bad_host() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::HOST,
            HeaderValue::from_static("127.0.0.1:8998"),
        );
        // Missing Origin must fail with 403 before token check
        assert_eq!(
            validate_api_headers(&headers).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        headers.insert(
            axum::http::header::ORIGIN,
            HeaderValue::from_static("https://evil.example.com"),
        );
        assert_eq!(
            validate_api_headers(&headers).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        headers.insert(axum::http::header::ORIGIN, HeaderValue::from_static("null"));
        assert_eq!(
            validate_api_headers(&headers).unwrap_err().0,
            StatusCode::FORBIDDEN
        );

        headers.insert(
            axum::http::header::HOST,
            HeaderValue::from_static("evil.example.com:8998"),
        );
        headers.insert(
            axum::http::header::ORIGIN,
            HeaderValue::from_static(config::FORWARD_ORIGIN),
        );
        assert_eq!(
            validate_api_headers(&headers).unwrap_err().0,
            StatusCode::FORBIDDEN
        );
    }
}
