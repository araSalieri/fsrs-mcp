use std::{process::exit, sync::Arc};

use chrono::Utc;
use fsrs_mcp::{config::Config, http, store::Store, tools::Tools};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("fsrs-mcp: {e}");
        exit(1);
    }
}

async fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    let store = Store::open(&config.db_path)
        .map_err(|e| format!("opening database {}: {e}", config.db_path))?;
    let listener = tokio::net::TcpListener::bind(&config.listen_addr)
        .await
        .map_err(|e| format!("listening on {}: {e}", config.listen_addr))?;
    eprintln!("fsrs-mcp listening on {}/mcp", config.listen_addr);
    let token = config.token.clone();
    let app = http::router(Tools::new(store, Arc::new(Utc::now), config), &token);
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}
