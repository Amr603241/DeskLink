use server::run_server;
use server::state::AppState;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;
use tracing::info;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "server=info,info".into()),
        )
        .init();

    let bind_addr: SocketAddr = std::env::var("DESKLINK_BIND")
        .unwrap_or_else(|_| "0.0.0.0:9000".to_string())
        .parse()
        .expect("DESKLINK_BIND must be a valid SocketAddr (e.g. 0.0.0.0:9000)");

    let listener = TcpListener::bind(bind_addr)
        .await
        .expect("failed to bind signaling server TCP listener");

    info!(%bind_addr, "DeskLink Signaling Server listening");

    let state = Arc::new(AppState::new());

    tokio::select! {
        _ = run_server(listener, state) => {}
        _ = tokio::signal::ctrl_c() => {
            info!("Shutdown signal received, stopping signaling server");
        }
    }
}
