use std::convert::Infallible;
use std::sync::OnceLock;
use std::time::Duration;

use chrono::Utc;
use dioxus::server::axum::{
    Router,
    http::{HeaderMap, StatusCode, header},
    response::{
        IntoResponse, Response,
        sse::{Event, KeepAlive, Sse},
    },
    routing::get,
};
use futures_util::stream;
use serde::Serialize;
use sqlx::SqlitePool;
use tokio::sync::broadcast;

use crate::server::{auth, db};

const CHANNEL_CAPACITY: usize = 256;

#[derive(Debug, Clone, Serialize)]
pub struct RealtimeEvent {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ledger_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_user_id: Option<i64>,
    pub ts: i64,
}

static REALTIME_HUB: OnceLock<broadcast::Sender<RealtimeEvent>> = OnceLock::new();

fn hub() -> &'static broadcast::Sender<RealtimeEvent> {
    REALTIME_HUB.get_or_init(|| {
        let (tx, _rx) = broadcast::channel(CHANNEL_CAPACITY);
        tx
    })
}

/// Broadcast a change within a specific ledger (transactions, accounts, categories, tags, inbound sync).
pub fn publish_ledger_change(ledger_id: i64, scope: &'static str) {
    let _ = hub().send(RealtimeEvent {
        kind: "ledger_changed",
        scope: Some(scope),
        ledger_id: Some(ledger_id),
        target_user_id: None,
        ts: Utc::now().timestamp_millis(),
    });
}

/// Broadcast a ledger-list or membership change targeting a specific user (and optionally all members of a ledger).
pub fn publish_user_ledgers_change(user_id: i64, ledger_id: Option<i64>) {
    let _ = hub().send(RealtimeEvent {
        kind: "user_ledgers_changed",
        scope: Some("ledgers"),
        ledger_id,
        target_user_id: Some(user_id),
        ts: Utc::now().timestamp_millis(),
    });
}

/// Broadcast a change affecting both members of `ledger_id` and an optional specific `target_user_id`
/// (e.g., when a user is added to or removed from a ledger).
pub fn publish_ledger_membership_change(ledger_id: i64, affected_user_id: Option<i64>) {
    let _ = hub().send(RealtimeEvent {
        kind: "user_ledgers_changed",
        scope: Some("ledger_members"),
        ledger_id: Some(ledger_id),
        target_user_id: affected_user_id,
        ts: Utc::now().timestamp_millis(),
    });
}

async fn user_can_receive_event(
    pool: &SqlitePool,
    user_id: i64,
    event: &RealtimeEvent,
) -> bool {
    if event.target_user_id == Some(user_id) {
        return true;
    }
    let Some(ledger_id) = event.ledger_id else {
        return false;
    };
    sqlx::query_scalar::<_, i64>(
        "SELECT 1 FROM ledger_members WHERE ledger_id = ? AND user_id = ? LIMIT 1",
    )
    .bind(ledger_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .is_some()
}

fn event_to_sse(event: &RealtimeEvent) -> Event {
    let payload = serde_json::to_string(event).unwrap_or_else(|_| "{}".to_string());
    Event::default().event("change").data(payload)
}

async fn sse_events_handler(headers: HeaderMap) -> Response {
    let pool = match db::get_db() {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                [(header::CACHE_CONTROL, "no-store")],
                "database unavailable",
            )
                .into_response();
        }
    };

    let Some(raw_token) = auth::extract_session_token_from_headers(&headers) else {
        return (
            StatusCode::UNAUTHORIZED,
            [(header::CACHE_CONTROL, "no-store")],
            "unauthorized",
        )
            .into_response();
    };

    let user = match auth::authenticate_session_token(pool, &raw_token).await {
        Ok(Some(u)) => u,
        _ => {
            return (
                StatusCode::UNAUTHORIZED,
                [(header::CACHE_CONTROL, "no-store")],
                "unauthorized",
            )
                .into_response();
        }
    };

    let user_id = user.id;
    let rx = hub().subscribe();
    let pool_clone = pool.clone();

    let initial_ready = stream::once(async {
        Ok::<Event, Infallible>(Event::default().event("ready").data("{\"ok\":true}"))
    });

    let updates = stream::unfold((rx, pool_clone, user_id), |(mut rx, pool, uid)| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if user_can_receive_event(&pool, uid, &ev).await {
                        return Some((Ok::<Event, Infallible>(event_to_sse(&ev)), (rx, pool, uid)));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    let fallback = RealtimeEvent {
                        kind: "sync_all",
                        scope: None,
                        ledger_id: None,
                        target_user_id: Some(uid),
                        ts: Utc::now().timestamp_millis(),
                    };
                    return Some((
                        Ok::<Event, Infallible>(event_to_sse(&fallback)),
                        (rx, pool, uid),
                    ));
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });

    let merged = futures_util::stream::StreamExt::chain(initial_ready, updates);
    let sse = Sse::new(merged).keep_alive(
        KeepAlive::new()
            .interval(Duration::from_secs(25))
            .text("keep-alive"),
    );

    (
        [
            (header::CACHE_CONTROL, "no-store, no-cache, no-transform"),
            (header::HeaderName::from_static("x-accel-buffering"), "no"),
        ],
        sse,
    )
        .into_response()
}

pub fn build_realtime_router() -> Router {
    Router::new().route("/api/events", get(sse_events_handler))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broadcast_publishes_and_delivers_event() {
        let mut rx = hub().subscribe();
        publish_ledger_change(42, "transactions");
        let ev = rx.recv().await.expect("should receive event");
        assert_eq!(ev.kind, "ledger_changed");
        assert_eq!(ev.ledger_id, Some(42));
        assert_eq!(ev.scope, Some("transactions"));
    }
}
