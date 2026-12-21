use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::Html,
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};

// ---------- Shared state ----------
struct AppState {
    db: Mutex<Connection>,
}

#[derive(Deserialize)]
struct LookupRequest {
    name: String,
    email: String,
}

#[derive(Serialize)]
struct LookupResponse {
    found: bool,
    message: String,
}

#[derive(Deserialize)]
struct AddRequest {
    name: String,
    email: String,
    message: String,
}

#[derive(Deserialize)]
struct DeleteRequest {
    name: String,
    email: String,
}

// ---------- Database setup + seed data ----------
fn init_db() -> Connection {
    let conn = Connection::open("messages.db").expect("failed to open database");

    conn.execute(
        "CREATE TABLE IF NOT EXISTS messages (
            id      INTEGER PRIMARY KEY AUTOINCREMENT,
            name    TEXT NOT NULL,
            email   TEXT NOT NULL,
            message TEXT NOT NULL,
            UNIQUE(name, email)
        )",
        [],
    )
    .expect("failed to create table");

    // Seed samples only if the table is empty.
    // NOTE: for production, remove these seeds and load real data via /api/add.
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))
        .unwrap();

    if count == 0 {
        let seeds = [
            ("Alice", "alice@example.com", "Hey Alice! Welcome back — you have 3 new letters waiting. 📬"),
            ("Bob", "bob@example.com", "Bob! Your secret message: the cake is a lie. 🍰"),
            ("Charlie", "charlie@example.com", "Hi Charlie, reminder: team lunch on Friday at noon! 🍕"),
        ];
        for (name, email, msg) in seeds {
            conn.execute(
                "INSERT INTO messages (name, email, message) VALUES (?1, ?2, ?3)",
                params![name, email, msg],
            )
            .unwrap();
        }
    }

    conn
}

// ---------- Handlers ----------
async fn index() -> Html<&'static str> {
    Html(include_str!("../static/index.html"))
}

async fn lookup(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<LookupRequest>,
) -> Json<LookupResponse> {
    const ALT_MESSAGE: &str =
        "Sorry, we couldn't verify your identity — no personal message to show. \
         Make sure the name and email you entered are the registered ones.";

    let name = payload.name.trim().to_string();
    let email = payload.email.trim().to_string();

    // Both name AND email must match the same row (case-insensitive).
    // Same alternate message for every failure so names can't be probed.
    let db = state.db.lock().unwrap();
    let row = db.query_row(
        "SELECT message FROM messages
         WHERE LOWER(name) = LOWER(?1) AND LOWER(email) = LOWER(?2)",
        params![name, email],
        |r| r.get::<_, String>(0),
    );

    match row {
        Ok(message) => Json(LookupResponse { found: true, message }),
        Err(_) => Json(LookupResponse {
            found: false,
            message: String::from(ALT_MESSAGE),
        }),
    }
}

fn admin_authorized(headers: &HeaderMap) -> bool {
    let key = std::env::var("ADMIN_KEY").unwrap_or_else(|_| "changeme".to_string());
    headers.get("x-admin-key").and_then(|v| v.to_str().ok()) == Some(key.as_str())
}

async fn add_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<AddRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !admin_authorized(&headers) {
        return Err((StatusCode::UNAUTHORIZED, "bad admin key".into()));
    }
    let db = state.db.lock().unwrap();
    db.execute(
        "INSERT INTO messages (name, email, message) VALUES (?1, ?2, ?3)
         ON CONFLICT(name, email) DO UPDATE SET message = excluded.message",
        params![payload.name.trim(), payload.email.trim(), payload.message],
    )
    .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true })))
}

async fn delete_message(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Json(payload): Json<DeleteRequest>,
) -> Result<Json<Value>, (StatusCode, String)> {
    if !admin_authorized(&headers) {
        return Err((StatusCode::UNAUTHORIZED, "bad admin key".into()));
    }
    let db = state.db.lock().unwrap();
    let n = db
        .execute(
            "DELETE FROM messages WHERE LOWER(name) = LOWER(?1) AND LOWER(email) = LOWER(?2)",
            params![payload.name.trim(), payload.email.trim()],
        )
        .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(json!({ "ok": true, "deleted": n })))
}

// ---------- Entry point ----------
#[tokio::main]
async fn main() {
    let state = Arc::new(AppState {
        db: Mutex::new(init_db()),
    });

    let app = Router::new()
        .route("/", get(index))
        .route("/api/lookup", post(lookup))
        .route("/api/add", post(add_message))
        .route("/api/delete", post(delete_message))
        .with_state(state);

    // Hosting platforms (Render, Railway, Fly.io) assign a port via the PORT env var
    let port = std::env::var("PORT").unwrap_or_else(|_| "3000".to_string());
    let addr = format!("0.0.0.0:{port}");
    let listener = tokio::net::TcpListener::bind(&addr)
        .await
        .expect("failed to bind port");

    println!("🚀 Message Viewer running at http://localhost:{port}");
    axum::serve(listener, app).await.unwrap();
}