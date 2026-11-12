//! The lobby side of the MCTS bots (docs/MCTS_ALPHA.md): allowed on the public server, refused with a reason outside the table the net
//! was trained on (player count, map, strategy cards, factions), accepted on that table.

use std::sync::Arc;

use reqwest::StatusCode;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use ti4_server::create_app;
use ti4_server::public::PublicConfig;
use ti4_server::session::GameRegistry;

struct Server {
    base: String,
    client: reqwest::Client,
    dir: std::path::PathBuf,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A server in public mode (`TI4_PUBLIC=1`), as the alpha runs.
async fn public_server() -> Server {
    ti4_server::session::random_bot::set_random_bot_delay_override(Some(0));
    let dir = std::env::temp_dir().join(format!("ti4_mcts_lobby_{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).unwrap();
    let cfg = PublicConfig {
        public: true,
        data_dir: Some(dir.clone()),
        build_commit: Some("test".into()),
        rate_limits: None,
        ..PublicConfig::default()
    };
    let app = create_app(Arc::new(GameRegistry::new().with_public(cfg)));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app.into_make_service_with_connect_info::<std::net::SocketAddr>()).await.unwrap()
    });
    Server { base: format!("http://127.0.0.1:{}", addr.port()), client: reqwest::Client::new(), dir }
}

impl Server {
    async fn create(&self, body: Value) -> (String, String) {
        let r = self.client.post(format!("{}/api/games", self.base)).json(&body).send().await.unwrap();
        let text = r.text().await.unwrap();
        let created: Value = serde_json::from_str(&text).unwrap_or_else(|_| panic!("create {body}: {text}"));
        (created["game_id"].as_str().unwrap().to_owned(), created["player_session"].as_str().unwrap().to_owned())
    }

    async fn post(&self, game: &str, route: &str, token: &str, body: Value) -> (StatusCode, String) {
        let r = self
            .client
            .post(format!("{}/api/games/{game}/lobby/{route}", self.base))
            .header("x-ti4-player-session", token)
            .json(&body)
            .send()
            .await
            .unwrap();
        (r.status(), r.text().await.unwrap())
    }
}

fn trained_table() -> Value {
    json!({"player_count": 4, "seed": 3, "nickname": "Host", "map_template": "4pLearnToPlayPoK", "strategy_card_set": "pok"})
}

#[tokio::test]
async fn the_public_lobby_lists_the_mcts_kinds() {
    let s = public_server().await;
    let (game, _) = s.create(trained_table()).await;
    let view: Value = s.client.get(format!("{}/api/games/{game}/lobby", s.base)).send().await.unwrap().json().await.unwrap();
    let kinds: Vec<&str> = view["bot_kinds"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(kinds, ["random", "smart", "mcts-fast", "mcts-strong"]);
}

#[tokio::test]
async fn an_mcts_bot_is_refused_outside_the_training_with_the_reason() {
    let s = public_server().await;
    for (body, needle) in [
        (json!({"player_count": 3, "seed": 1, "nickname": "H", "strategy_card_set": "pok"}), "four players"),
        (json!({"player_count": 6, "seed": 1, "nickname": "H", "strategy_card_set": "pok"}), "four players"),
        (json!({"player_count": 4, "seed": 1, "nickname": "H", "map_template": "4pOuterRim", "strategy_card_set": "pok"}), "Learn to Play"),
        (json!({"player_count": 4, "seed": 1, "nickname": "H", "map_template": "4pLearnToPlayPoK"}), "strategy cards"),
    ] {
        let (game, host) = s.create(body.clone()).await;
        for kind in ["mcts-fast", "mcts-strong"] {
            let (status, text) = s.post(&game, "bots", &host, json!({"kind": kind, "count": 1})).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {text}");
            assert!(text.contains(needle) && text.contains("Rule bot"), "{body}: {text}");
        }
        // The rule bot is still fine there.
        let (status, text) = s.post(&game, "bots", &host, json!({"kind": "smart", "count": 1})).await;
        assert_eq!(status, StatusCode::OK, "{text}");
    }
}

#[tokio::test]
async fn the_trained_table_takes_mcts_bots_and_starts_only_with_the_four_factions() {
    let s = public_server().await;
    // Three bots with the factions of the net, the host with a fifth faction: refused at Start with the reason.
    let (game, host) = s.create(trained_table()).await;
    for (kind, faction) in [("mcts-fast", "letnev"), ("mcts-strong", "xxcha"), ("mcts-fast", "jolnar")] {
        let (status, text) = s.post(&game, "bots", &host, json!({"kind": kind, "faction": faction})).await;
        assert_eq!(status, StatusCode::OK, "{text}");
    }
    let lobby: Value = s.client.get(format!("{}/api/games/{game}/lobby", s.base)).send().await.unwrap().json().await.unwrap();
    let names: Vec<&str> = lobby["slots"].as_array().unwrap().iter().filter_map(|x| x["nickname"].as_str()).collect();
    assert_eq!(names, ["Host", "MCTS fast 1", "MCTS strong 1", "MCTS fast 2"]);
    let bots: Vec<&str> = lobby["slots"].as_array().unwrap().iter().filter_map(|x| x["bot"].as_str()).collect();
    assert_eq!(bots, ["mcts-fast", "mcts-strong", "mcts-fast"]);
    let host_id = lobby["host_player_id"].as_str().unwrap();
    let (status, text) = s.post(&game, "seat-faction", &host, json!({"player_id": host_id, "faction": "hacan"})).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let (status, text) = s.post(&game, "start", &host, json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{text}");
    assert!(text.contains("Sol, Letnev, Xxcha and Jol-Nar"), "{text}");
    // Choosing Sol for the host makes it the trained table: Start works.
    let (status, text) = s.post(&game, "seat-faction", &host, json!({"player_id": host_id, "faction": "sol"})).await;
    assert_eq!(status, StatusCode::OK, "{text}");
    let (status, text) = s.post(&game, "start", &host, json!({})).await;
    assert_eq!(status, StatusCode::OK, "{text}");
}
