pub mod handler;
pub mod state;

use crate::state::AppState;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::error;

/// Accepts incoming TCP connections and spawns a WebSocket signaling handler for each.
pub async fn run_server(listener: TcpListener, state: Arc<AppState>) {
    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                let state = Arc::clone(&state);
                tokio::spawn(handler::handle_connection(stream, addr, state));
            }
            Err(err) => {
                error!(%err, "Failed to accept TCP connection");
            }
        }
    }
}
