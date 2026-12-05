//! The web server that hosts the widget.

mod routes;
mod templates;

use std::net::SocketAddr;

use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;
use tracing::info;

use crate::app::error::ServeError;
use crate::app::state::AppState;

pub use routes::router;

/// Claims the port up front, so a clash is reported before anything is
/// announced to the user.
pub async fn bind(address: SocketAddr) -> Result<TcpListener, ServeError> {
    TcpListener::bind(address)
        .await
        .map_err(|source| ServeError::Bind {
            address: address.to_string(),
            source,
        })
}

/// Serves the widget until cancelled.
pub async fn serve(
    listener: TcpListener,
    state: AppState,
    shutdown: CancellationToken,
) -> Result<(), ServeError> {
    if let Ok(address) = listener.local_addr() {
        info!(%address, "widget server listening");
    }

    axum::serve(listener, router(state))
        .with_graceful_shutdown(async move { shutdown.cancelled().await })
        .await
        .map_err(ServeError::Serve)
}

#[cfg(test)]
mod tests {
    use super::*;

    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    use crate::app::config;
    use miband_heart_rate::Link;
    use miband_heart_rate::measurement::Contact;

    fn state() -> AppState {
        AppState::new(&config::Widget {
            history_seconds: 90,
            min_bpm: 55,
            max_bpm: 175,
            stale_after_seconds: 8,
        })
    }

    async fn get(state: AppState, path: &str) -> (StatusCode, header::HeaderMap, String) {
        let response = router(state)
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        let status = response.status();
        let headers = response.headers().clone();
        let bytes = response
            .into_body()
            .collect()
            .await
            .expect("body")
            .to_bytes();

        (
            status,
            headers,
            String::from_utf8_lossy(&bytes).into_owned(),
        )
    }

    #[tokio::test]
    async fn serves_the_widget_page() {
        let (status, _, body) = get(state(), "/").await;

        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("class=\"hr\""));
        assert!(body.contains("hr__value"));
        assert!(body.contains("hr__spark-line"));
        assert!(body.contains("/static/widget.css"));
        assert!(body.contains("/static/widget.js"));
    }

    #[tokio::test]
    async fn the_widget_page_carries_the_configured_settings() {
        let (_, _, body) = get(state(), "/").await;

        assert!(body.contains("data-history-seconds=\"90\""), "{body}");
        assert!(body.contains("data-min-bpm=\"55\""));
        assert!(body.contains("data-max-bpm=\"175\""));
        assert!(body.contains("data-stale-after-seconds=\"8\""));
        assert!(body.contains("data-state=\"offline\""));
    }

    #[tokio::test]
    async fn the_widget_page_reflects_the_current_state() {
        let state = state();
        state.set_link(Link::Streaming);
        state.push_sample(88, Contact::Detected);

        let (_, _, body) = get(state, "/").await;
        assert!(body.contains("data-state=\"live\""), "{body}");
    }

    #[tokio::test]
    async fn reports_health() {
        let (status, _, body) = get(state(), "/healthz").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "ok");
    }

    #[tokio::test]
    async fn reports_the_current_reading_as_json() {
        let state = state();
        state.set_link(Link::Streaming);
        state.push_sample(101, Contact::Detected);

        let (status, _, body) = get(state, "/api/heartrate").await;
        assert_eq!(status, StatusCode::OK);

        let json: serde_json::Value = serde_json::from_str(&body).expect("valid json");
        assert_eq!(json["display"], "live");
        assert_eq!(json["current"]["bpm"], 101);
        assert_eq!(json["current"]["contact"], "detected");
        assert_eq!(json["link"]["state"], "streaming");
    }

    #[tokio::test]
    async fn reports_no_reading_before_anything_arrives() {
        let (_, _, body) = get(state(), "/api/heartrate").await;

        let json: serde_json::Value = serde_json::from_str(&body).expect("valid json");
        assert_eq!(json["display"], "offline");
        assert!(json["current"].is_null());
    }

    #[tokio::test]
    async fn serves_the_history_with_its_settings() {
        let state = state();
        state.set_link(Link::Streaming);
        for bpm in [70, 72, 74] {
            state.push_sample(bpm, Contact::Detected);
        }

        let (status, _, body) = get(state, "/api/history").await;
        assert_eq!(status, StatusCode::OK);

        let json: serde_json::Value = serde_json::from_str(&body).expect("valid json");
        assert_eq!(json["history"].as_array().expect("array").len(), 3);
        assert_eq!(json["settings"]["history_seconds"], 90);
        assert_eq!(json["history"][2]["bpm"], 74);
    }

    #[tokio::test]
    async fn serves_the_stylesheet_and_script_with_their_own_types() {
        let (status, headers, body) = get(state(), "/static/widget.css").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "text/css; charset=utf-8");
        assert!(body.contains("--hr-accent"));

        let (status, headers, body) = get(state(), "/static/widget.js").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            headers[header::CONTENT_TYPE],
            "text/javascript; charset=utf-8"
        );
        assert!(body.contains("EventSource"));
    }

    #[tokio::test]
    async fn never_lets_a_browser_source_cache_the_widget() {
        for path in [
            "/",
            "/static/widget.css",
            "/static/widget.js",
            "/api/heartrate",
        ] {
            let (_, headers, _) = get(state(), path).await;
            assert_eq!(
                headers[header::CACHE_CONTROL],
                "no-store",
                "{path} should not be cached"
            );
        }
    }

    #[tokio::test]
    async fn unknown_paths_are_not_found() {
        let (status, _, _) = get(state(), "/nope").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn opens_the_event_stream_with_a_snapshot() {
        let state = state();
        state.set_link(Link::Streaming);
        state.push_sample(66, Contact::Detected);

        let response = router(state)
            .oneshot(
                Request::builder()
                    .uri("/events")
                    .body(Body::empty())
                    .expect("request"),
            )
            .await
            .expect("response");

        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/event-stream"
        );

        // The stream never ends, so read only the first chunk.
        let mut body = response.into_body().into_data_stream();
        let chunk = futures_util::StreamExt::next(&mut body)
            .await
            .expect("a first message")
            .expect("readable");
        let text = String::from_utf8_lossy(&chunk);

        assert!(text.starts_with("event: snapshot"), "{text}");
        assert!(text.contains("\"bpm\":66"), "{text}");
        assert!(text.contains("\"display\":\"live\""), "{text}");
    }
}
