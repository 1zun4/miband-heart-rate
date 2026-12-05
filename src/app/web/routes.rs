//! Everything the server answers.

use std::convert::Infallible;

use askama::Template;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::stream::{Stream, StreamExt};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::wrappers::errors::BroadcastStreamRecvError;
use tracing::error;

use crate::app::state::{AppState, Event, Snapshot};

use super::templates;

const WIDGET_CSS: &str = include_str!("../../../assets/widget.css");
const WIDGET_JS: &str = include_str!("../../../assets/widget.js");

/// Browser sources are long-lived; never let them hold on to a stale asset.
const NO_STORE: (header::HeaderName, &str) = (header::CACHE_CONTROL, "no-store");

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(widget))
        .route("/events", get(events))
        .route("/api/heartrate", get(heartrate))
        .route("/api/history", get(history))
        .route("/healthz", get(health))
        .route("/static/widget.css", get(widget_css))
        .route("/static/widget.js", get(widget_js))
        .with_state(state)
}

async fn widget(State(state): State<AppState>) -> Response {
    let page = templates::Widget {
        display: state.display(),
        settings: state.settings(),
    };

    match page.render() {
        Ok(html) => ([NO_STORE], Html(html)).into_response(),
        Err(err) => {
            error!(%err, "could not render the widget page");
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "The widget page could not be rendered.",
            )
                .into_response()
        }
    }
}

/// A live stream of the whole picture.
///
/// Every message carries a complete snapshot rather than a delta, so a widget
/// that misses one is still correct after the next.
async fn events(
    State(state): State<AppState>,
) -> Sse<impl Stream<Item = Result<SseEvent, Infallible>>> {
    // Subscribe before taking the snapshot, so nothing can slip through the
    // gap between the two.
    let receiver = state.subscribe();
    let initial = state.snapshot();

    let updates = BroadcastStream::new(receiver).map(move |item| {
        let snapshot = match item {
            Ok(Event::Sample(snapshot) | Event::Link(snapshot)) => *snapshot,
            // Falling behind is recoverable: send the current truth instead.
            Err(BroadcastStreamRecvError::Lagged(_)) => state.snapshot(),
        };
        encode("update", &snapshot)
    });

    let stream =
        futures_util::stream::once(async move { encode("snapshot", &initial) }).chain(updates);

    Sse::new(stream).keep_alive(KeepAlive::default())
}

fn encode(name: &str, snapshot: &Snapshot) -> Result<SseEvent, Infallible> {
    let event = SseEvent::default().event(name);
    Ok(event.json_data(snapshot).unwrap_or_else(|err| {
        error!(%err, "could not serialise a snapshot");
        SseEvent::default().comment("snapshot could not be serialised")
    }))
}

async fn heartrate(State(state): State<AppState>) -> Response {
    let snapshot = state.snapshot();
    (
        [NO_STORE],
        Json(serde_json::json!({
            "display": snapshot.display,
            "current": snapshot.current,
            "link": snapshot.link,
            "now": snapshot.now,
        })),
    )
        .into_response()
}

async fn history(State(state): State<AppState>) -> Response {
    ([NO_STORE], Json(state.snapshot())).into_response()
}

async fn health() -> &'static str {
    "ok"
}

async fn widget_css() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        WIDGET_CSS,
    )
        .into_response()
}

async fn widget_js() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
        ],
        WIDGET_JS,
    )
        .into_response()
}
