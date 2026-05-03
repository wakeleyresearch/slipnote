//! Standalone entry point for the HiBeams signaling relay.

use std::net::SocketAddr;
use std::time::Duration;

use anyhow::Result;
use clap::Parser;
use highlight_notes_relay::{serve, Config};

#[derive(Debug, Parser)]
#[command(name = "highlight-notes-relay", version, about = "HiBeams signaling relay (opaque pass-through)")]
struct Cli {
    /// Address to bind, e.g. 127.0.0.1:7443.
    #[arg(long, default_value = "127.0.0.1:7443")]
    bind: SocketAddr,

    /// Maximum simultaneous pairing rooms.
    #[arg(long, default_value_t = 4096)]
    max_rooms: usize,

    /// Idle timeout (seconds) before a room is evicted.
    #[arg(long, default_value_t = 600)]
    idle_timeout_secs: u64,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_target(false)
        .init();

    let config = Config {
        bind: cli.bind,
        max_rooms: cli.max_rooms,
        idle_timeout: Duration::from_secs(cli.idle_timeout_secs),
    };

    serve(config).await
}
