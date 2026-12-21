use axum::{
    extract::State,
    response::Html,
    routing::{get, post},
    Json, Router,
};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::process::Command;
use std::sync::{Arc, Mutex};

// ---------- Shared state ----------
struct AppState {
    db: Mutex<Connection>,
    /// The email detected from the machine this server runs on.
    /// The user never types it — it is verified silently.
    system_email: Option<String>,
}

#[derive(Deserialize)]
struct LookupRequest {
    name: String,
}

#[derive(Serialize)]
struct LookupResponse {
    found: bool,
    message: String,
}

// ---------- Detect the machine's default email ----------
//
// A browser cannot read the system email, but the server can — it runs
// on the same machine. We try, in order:
//   1. Common environment variables
//   2. `git config --global user.email` (present on most dev machines)
//   3. Windows only: `whoami /upn` (Microsoft / Entra ID accounts)
fn detect_system_email() -> Option<String> {
    // 1. Environment variables
    for var in ["EMAIL", "USEREMAIL", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
        if let Ok(v) = std::env::var(var) {
            let v = v.trim().to_string();
            if v.contains('@') {
                return Some(v);
            }
        }
    }

    // 2. Git global config (works on Windows, macOS, Linux)
    if let Ok(output) = Command::new("git")
        .args(["config", "--global", "user.email"])
        .output()
    {
        let v = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if v.contains('@') {
            return Some(v);
        }
    }

    // 3. Windows: User Principal Name (Azure AD / Microsoft account)
    #[cfg(target_os = "windows")]
    {
        if let Ok(output) = Command::new("whoami").arg("/upn").output() {
            let v = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if v.contains('@') && !v.starts_with("INFO") {
                return Some(v);
            }
        }
    }

    None
}

// ---------- Database setup + seed data ----------
fn init_db() -> Connection {
    let conn = Connection::open("messages.db").expect("failed to open database");

    // Create the table with the new schema if it doesn't exist yet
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

    // Simple migration: databases created by the older version have no
    // `email` column — add it if missing.
    let has_email: bool = conn
        .prepare("PRAGMA table_info(messages)")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .any(|c| c.as_deref() == Ok("email"));
    if !has_email {
        conn.execute("ALTER TABLE messages ADD COLUMN email TEXT NOT NULL DEFAULT ''", [])
            .expect("failed to migrate table");
        println!("Migrated database: added 'email' column.");
    }

    // Seed samples only if the table is empty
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
        println!("Seeded database with sample messages.");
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
         Make sure this is your device and your registered name.";

    let name = payload.name.trim().to_string();

    // Identity check part 1: did we detect a system email at all?
    let email = match &state.system_email {
        Some(e) => e.clone(),
        None => {
            return Json(LookupResponse {
                found: false,
                message: String::from(
                    "No email identity found on this device, so we can't verify you.",
                ),
            })
        }
    };

    // Identity check part 2: name AND email must both match the same row.
    // Case-insensitive on both. If either is wrong we return the SAME
    // alternate message, so nobody can probe which names exist.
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

// ---------- Entry point ----------
#[tokio::main]
async fn main() {
    let system_email = detect_system_email();

    match &system_email {
        Some(e) => println!("✉️  Detected system email: {e}"),
        None => println!(
            "⚠️  No system email detected. Set one with:\n\
             \tgit config --global user.email you@example.com\n\
             \t(or set the EMAIL environment variable)"
        ),
    }

    let state = Arc::new(AppState {
        db: Mutex::new(init_db()),
        system_email,
    });

    let app = Router::new()
        .route("/", get(index))
        .route("/api/lookup", post(lookup))
        .with_state(state);

    let listener = tokio::net::TcpListener::bind("0.0.0.0:3000")
        .await
        .expect("failed to bind port 3000");

    println!("🚀 Message Viewer running at http://localhost:3000");
    axum::serve(listener, app).await.unwrap();
}