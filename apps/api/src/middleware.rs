use std::{sync::Arc, time::Instant};

use axum::{
    Json,
    extract::{Request, State},
    http::{HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};
use uuid::Uuid;

use crate::{error::AppState, resilience::extract_client_ip};

fn is_probe_or_metrics(path: &str) -> bool {
    matches!(
        path,
        "/healthz" | "/readyz" | "/api/v1/health" | "/metrics"
    )
}

pub async fn request_id_middleware(mut request: Request, next: Next) -> Response {
    let header_name = HeaderName::from_static("x-request-id");
    let request_id = request
        .headers()
        .get(&header_name)
        .and_then(|value| value.to_str().ok())
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.len() <= 128 && value.is_ascii())
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());

    if let Ok(value) = HeaderValue::from_str(&request_id) {
        request.headers_mut().insert(header_name.clone(), value);
    }
    let mut response = next.run(request).await;
    if let Ok(value) = HeaderValue::from_str(&request_id) {
        response.headers_mut().insert(header_name, value);
    }
    response
}

pub async fn instance_header_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    if let Ok(val) = HeaderValue::from_str(&state.config.instance_id) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-instance-id"), val);
    }
    response
}

pub async fn security_headers_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    if state.config.is_production {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    response
}

pub async fn observability_and_shedding_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path().to_owned();
    let method = request.method().clone();
    let request_id = request
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("-")
        .to_owned();
    let probe = is_probe_or_metrics(&path);

    let _permit = if !probe {
        match state.api_semaphore.clone().try_acquire_owned() {
            Ok(permit) => Some(permit),
            Err(_) => {
                state.metrics.record_load_shed();
                state.metrics.record_request(StatusCode::SERVICE_UNAVAILABLE.as_u16(), 0);
                tracing::warn!(
                    method = %method,
                    path = %path,
                    request_id = %request_id,
                    instance_id = %state.config.instance_id,
                    "load shedder rejected request at concurrency limit"
                );
                let mut res = (
                    StatusCode::SERVICE_UNAVAILABLE,
                    Json(serde_json::json!({
                        "error": "Server is busy handling traffic. Please retry in a moment."
                    })),
                )
                    .into_response();
                res.headers_mut()
                    .insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
                return res;
            }
        }
    } else {
        None
    };

    let _in_flight = if !probe {
        Some(state.shutdown.track_request())
    } else {
        None
    };

    let started = Instant::now();
    state.metrics.inc_active();
    let response = next.run(request).await;
    state.metrics.dec_active();
    let elapsed_ms = started.elapsed().as_millis() as u64;
    let status_code = response.status().as_u16();
    state.metrics.record_request(status_code, elapsed_ms);

    if !probe {
        tracing::info!(
            method = %method,
            path = %path,
            status = status_code,
            latency_ms = elapsed_ms,
            request_id = %request_id,
            instance_id = %state.config.instance_id,
            "http request completed"
        );
    }

    response
}

pub async fn rate_limit_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    if is_probe_or_metrics(path) || path.starts_with("/api/v1/auth/") || path.starts_with("/docs") {
        return next.run(request).await;
    }

    let ip = extract_client_ip(request.headers());
    let decision = state.api_limiter.check(&format!("api:{ip}"));
    if !decision.allowed {
        state.metrics.record_rate_limited();
        let mut res = (
            StatusCode::TOO_MANY_REQUESTS,
            Json(serde_json::json!({
                "error": "Rate limit exceeded. Please slow down and retry shortly."
            })),
        )
            .into_response();
        if let Ok(v) = HeaderValue::from_str(&decision.retry_after_secs.to_string()) {
            res.headers_mut().insert(header::RETRY_AFTER, v);
        }
        if let Ok(v) = HeaderValue::from_str(&decision.limit.to_string()) {
            res.headers_mut()
                .insert(HeaderName::from_static("x-ratelimit-limit"), v);
        }
        res.headers_mut().insert(
            HeaderName::from_static("x-ratelimit-remaining"),
            HeaderValue::from_static("0"),
        );
        return res;
    }

    let mut response = next.run(request).await;
    if let Ok(v) = HeaderValue::from_str(&decision.limit.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-ratelimit-limit"), v);
    }
    if let Ok(v) = HeaderValue::from_str(&decision.remaining.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-ratelimit-remaining"), v);
    }
    response
}

pub async fn cache_invalidation_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    let is_mutation = matches!(
        request.method(),
        &Method::POST | &Method::PUT | &Method::PATCH | &Method::DELETE
    );
    let business_id = if is_mutation {
        request
            .headers()
            .get("x-business-id")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| Uuid::parse_str(v).ok())
    } else {
        None
    };

    let response = next.run(request).await;
    if let Some(biz_id) = business_id
        && response.status().is_success()
    {
        state.cache.invalidate_business(biz_id);
    }
    response
}

pub async fn timeout_middleware(
    State(state): State<Arc<AppState>>,
    request: Request,
    next: Next,
) -> Response {
    match tokio::time::timeout(state.config.request_timeout, next.run(request)).await {
        Ok(response) => response,
        Err(_) => (
            StatusCode::GATEWAY_TIMEOUT,
            Json(serde_json::json!({ "error": "Request timed out. Please try again." })),
        )
            .into_response(),
    }
}
