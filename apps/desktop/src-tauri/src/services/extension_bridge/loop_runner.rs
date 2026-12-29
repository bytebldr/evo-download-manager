use super::handlers::handle_extension_message;
use crate::state::AppState;
use edm_ipc::ExtensionMessage;

pub fn spawn_extension_bridge(state: AppState, rt_handle: tokio::runtime::Handle) {
    rt_handle.spawn(async move {
        use axum::extract::State as AxumState;
        use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
        use axum::routing::post;
        use axum::{Json, Router};
        use tower_http::cors::{AllowOrigin, CorsLayer};

        let app = Router::new()
            .route(
                "/api",
                post(
                    |headers: HeaderMap,
                     AxumState(state): AxumState<AppState>,
                     Json(msg): Json<ExtensionMessage>| async move {
                        // Guard 1: Strict Host enforcement (127.0.0.1:8998 or localhost:8998)
                        let host_val = headers
                            .get(axum::http::header::HOST)
                            .and_then(|h| h.to_str().ok());
                        if !crate::ws_server::is_valid_loopback_host(host_val, 8998) {
                            return Err((
                                StatusCode::FORBIDDEN,
                                "Forbidden: Host must be loopback",
                            ));
                        }

                        // Guard 2: Token verification on /api requests
                        let auth_header = headers
                            .get(axum::http::header::AUTHORIZATION)
                            .and_then(|a| a.to_str().ok())
                            .or_else(|| headers.get("x-edm-token").and_then(|a| a.to_str().ok()));

                        let token_valid = if let Some(auth) = auth_header {
                            let clean_token = auth.strip_prefix("Bearer ").unwrap_or(auth).trim();
                            state.ws_manager.verify_token_constant_time(clean_token)
                        } else {
                            false
                        };

                        if !token_valid {
                            return Err((
                                StatusCode::UNAUTHORIZED,
                                "Unauthorized: Valid token required",
                            ));
                        }

                        // Guard 3: Strict Origin & Fetch-Site check (allowlisted browser extensions or Tauri WebView only)
                        let is_trusted_origin = |o: &str| -> bool {
                            let trimmed = o.trim().trim_end_matches('/');
                            let is_chrome = trimmed
                                .strip_prefix("chrome-extension://")
                                .map(|rest| {
                                    let ext_id = rest.split('/').next().unwrap_or(rest);
                                    edm_ipc::extensions::CHROMIUM_ALLOWED_IDS.contains(&ext_id)
                                })
                                .unwrap_or(false);
                            let is_firefox = trimmed.starts_with("moz-extension://")
                                && headers
                                    .get("x-edm-extension-id")
                                    .and_then(|v| v.to_str().ok())
                                    == Some(edm_ipc::extensions::FIREFOX_GECKO_ID);
                            let is_tauri = trimmed == "tauri://localhost"
                                || trimmed == "http://tauri.localhost"
                                || trimmed == "https://tauri.localhost";
                            is_chrome || is_firefox || is_tauri
                        };

                        if let Some(sec_site) = headers.get("sec-fetch-site") {
                            if sec_site.to_str().ok() == Some("cross-site") {
                                let allowed = headers
                                    .get(axum::http::header::ORIGIN)
                                    .and_then(|o| o.to_str().ok())
                                    .is_some_and(is_trusted_origin);
                                if !allowed {
                                    return Err((
                                        StatusCode::FORBIDDEN,
                                        "Forbidden: Cross-site request rejected",
                                    ));
                                }
                            }
                        }

                        if let Some(origin) = headers.get(axum::http::header::ORIGIN) {
                            if let Ok(o) = origin.to_str() {
                                if !is_trusted_origin(o) {
                                    return Err((
                                        StatusCode::FORBIDDEN,
                                        "Forbidden: Untrusted Origin",
                                    ));
                                }
                            }
                        }

                        let reply = handle_extension_message(msg, &state).await;
                        Ok(Json(reply))
                    },
                ),
            )
            .layer(
                CorsLayer::new()
                    .allow_origin(AllowOrigin::predicate(|origin: &HeaderValue, _| {
                        if let Ok(s) = origin.to_str() {
                            let trimmed = s.trim().trim_end_matches('/');
                            let is_chrome = trimmed
                                .strip_prefix("chrome-extension://")
                                .map(|rest| {
                                    let ext_id = rest.split('/').next().unwrap_or(rest);
                                    edm_ipc::extensions::CHROMIUM_ALLOWED_IDS.contains(&ext_id)
                                })
                                .unwrap_or(false);
                            let is_tauri = trimmed == "tauri://localhost"
                                || trimmed == "http://tauri.localhost"
                                || trimmed == "https://tauri.localhost";
                            is_chrome || is_tauri
                        } else {
                            false
                        }
                    }))
                    .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
                    .allow_headers([
                        axum::http::header::CONTENT_TYPE,
                        axum::http::header::AUTHORIZATION,
                        axum::http::header::HeaderName::from_static("x-edm-token"),
                        axum::http::header::HeaderName::from_static("x-edm-extension-id"),
                    ]),
            )
            .with_state(state);

        match tokio::net::TcpListener::bind("127.0.0.1:8998").await {
            Ok(listener) => {
                if let Err(e) = axum::serve(listener, app).await {
                    tracing::warn!("Extension HTTP bridge on 127.0.0.1:8998 stopped: {}", e);
                }
            }
            Err(e) => {
                tracing::warn!(
                    "Extension HTTP bridge failed to bind 127.0.0.1:8998 ({}); continuing with WebSocket only",
                    e
                );
            }
        }
    });
}
