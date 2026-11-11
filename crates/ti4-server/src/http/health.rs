//! Health check endpoint.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use serde::Serialize;

use ti4_host::protocol::PROTOCOL_VERSION;

use crate::session::GameRegistry;

/// Health check response payload.
#[derive(Debug, Serialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub protocol_version: u16,
    pub commit: String,
    pub public: bool,
    /// What the MCTS seats of this process did so far (`docs/MCTS_ALPHA.md`).
    pub mcts: MctsHealth,
}

/// The counters of `ti4_mcts_bot::COUNTERS`: questions an MCTS seat answered, of them searched, the milliseconds spent answering and
/// the longest single answer, and the questions handed back to the rule bot.
#[derive(Debug, Serialize)]
pub struct MctsHealth {
    pub answered: u64,
    pub searched: u64,
    pub total_ms: u64,
    pub max_ms: u64,
    pub fallbacks: u64,
}

/// Handler for `GET /health`.
pub async fn health_handler(State(registry): State<Arc<GameRegistry>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        status: "ok",
        protocol_version: PROTOCOL_VERSION,
        commit: registry.public().build_commit(),
        public: registry.public().is_public(),
        mcts: {
            use std::sync::atomic::Ordering::Relaxed;
            let c = &ti4_mcts_bot::COUNTERS;
            MctsHealth {
                answered: c.answered.load(Relaxed),
                searched: c.searched.load(Relaxed),
                total_ms: c.nanos.load(Relaxed) / 1_000_000,
                max_ms: c.max_nanos.load(Relaxed) / 1_000_000,
                fallbacks: c.fallbacks.load(Relaxed),
            }
        },
    })
}
