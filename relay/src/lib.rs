//! HiBeams signaling relay.
//!
//! A minimal WebSocket pass-through that pairs two peers by `pairingId` and
//! forwards opaque encrypted frames between them. The relay never inspects
//! payload contents, never persists anything, and never logs ciphertext.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::WebSocketStream;
use tracing::{debug, info, warn};

pub mod hub;
pub mod protocol;

pub use hub::{ForwardOutcome, Hub, JoinOutcome};
pub use protocol::{ClientMessage, Role, ServerMessage};

/// Server configuration.
#[derive(Debug, Clone)]
pub struct Config {
    pub bind: SocketAddr,
    pub max_rooms: usize,
    pub idle_timeout: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: "127.0.0.1:7443".parse().unwrap(),
            max_rooms: 4096,
            idle_timeout: Duration::from_secs(600),
        }
    }
}

/// Encapsulates the running server. Most callers should use [`serve`] which
/// runs until interrupted; use `Server` directly when you need to know the
/// bound address (e.g. tests with port `0`).
pub struct Server {
    listener: TcpListener,
    hub: Arc<Hub>,
    config: Config,
    local_addr: SocketAddr,
}

impl Server {
    /// Bind a listener and prepare the hub.
    pub async fn new(config: Config) -> Result<Self> {
        let listener = TcpListener::bind(config.bind)
            .await
            .with_context(|| format!("bind {}", config.bind))?;
        let local_addr = listener.local_addr().context("listener local_addr")?;
        let hub = Arc::new(Hub::new(config.max_rooms));
        Ok(Self {
            listener,
            hub,
            config,
            local_addr,
        })
    }

    /// Address the server is actually bound to (resolved if `:0` was used).
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Run forever, accepting connections. Returns when `shutdown` resolves.
    pub async fn run<F>(self, shutdown: F) -> Result<()>
    where
        F: std::future::Future<Output = ()>,
    {
        let Server {
            listener,
            hub,
            config,
            local_addr,
        } = self;
        info!(addr = %local_addr, max_rooms = config.max_rooms, "relay listening");

        // Idle eviction loop.
        let evict_hub = Arc::clone(&hub);
        let idle_timeout = config.idle_timeout;
        // Tick at most every 30s and at least every 1s; never sleep longer than
        // the configured idle timeout.
        let tick = idle_timeout.min(Duration::from_secs(30)).max(Duration::from_secs(1));
        let evictor = tokio::spawn(async move {
            let mut interval = tokio::time::interval(tick);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let removed = evict_hub.evict_idle(idle_timeout);
                if removed > 0 {
                    debug!(removed, "evicted idle rooms");
                }
            }
        });

        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                _ = &mut shutdown => {
                    info!("shutdown requested");
                    break;
                }
                accept = listener.accept() => {
                    match accept {
                        Ok((stream, peer_addr)) => {
                            let hub = Arc::clone(&hub);
                            tokio::spawn(async move {
                                if let Err(e) = handle_tcp(hub, stream, peer_addr).await {
                                    debug!(?peer_addr, error = %e, "session ended with error");
                                }
                            });
                        }
                        Err(e) => {
                            warn!(error = %e, "accept failed");
                        }
                    }
                }
            }
        }

        evictor.abort();
        Ok(())
    }
}

/// Convenience: bind, run until Ctrl-C, and exit.
pub async fn serve(config: Config) -> Result<()> {
    let server = Server::new(config).await?;
    server
        .run(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
}

async fn handle_tcp(
    hub: Arc<Hub>,
    stream: TcpStream,
    peer_addr: SocketAddr,
) -> Result<()> {
    let ws = tokio_tungstenite::accept_async(stream)
        .await
        .context("websocket handshake")?;
    handle_session(hub, ws, peer_addr).await
}

async fn handle_session<S>(
    hub: Arc<Hub>,
    ws: WebSocketStream<S>,
    peer_addr: SocketAddr,
) -> Result<()>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let (mut ws_tx, mut ws_rx) = ws.split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();

    // Joined state for this connection.
    let mut state: Option<(String, Role)> = None;

    debug!(?peer_addr, "session opened");

    'outer: loop {
        tokio::select! {
            // Drain outbound queue from the hub.
            msg = out_rx.recv() => {
                match msg {
                    Some(m) => {
                        if ws_tx.send(m).await.is_err() {
                            debug!(?peer_addr, "websocket send failed; closing");
                            break 'outer;
                        }
                    }
                    None => break 'outer,
                }
            }
            // Read inbound websocket frames.
            frame = ws_rx.next() => {
                let frame = match frame {
                    Some(Ok(f)) => f,
                    Some(Err(e)) => {
                        debug!(?peer_addr, error = %e, "websocket read error");
                        break 'outer;
                    }
                    None => {
                        debug!(?peer_addr, "websocket closed by peer");
                        break 'outer;
                    }
                };

                match frame {
                    Message::Text(text) => {
                        let bytes = text.len();
                        let parsed: Result<ClientMessage, _> = serde_json::from_str(&text);
                        let msg = match parsed {
                            Ok(m) => m,
                            Err(_) => {
                                debug!(?peer_addr, bytes, "rejecting malformed frame");
                                let err = ServerMessage::Error { reason: "invalid_json".into() };
                                let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                let _ = out_tx.send(Message::Close(None));
                                // Loop will drain and close.
                                continue;
                            }
                        };

                        match msg {
                            ClientMessage::Join { pairing_id, role } => {
                                if state.is_some() {
                                    debug!(?peer_addr, "rejecting duplicate join");
                                    let err = ServerMessage::Error { reason: "already_joined".into() };
                                    let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                    let _ = out_tx.send(Message::Close(None));
                                    continue;
                                }
                                let outcome = hub.join(&pairing_id, role, out_tx.clone());
                                match outcome {
                                    JoinOutcome::Created | JoinOutcome::Paired => {
                                        state = Some((pairing_id, role));
                                        let ack = ServerMessage::Joined { role };
                                        if out_tx.send(Message::Text(serde_json::to_string(&ack)?.into())).is_err() {
                                            break 'outer;
                                        }
                                        debug!(?peer_addr, ?role, "joined");
                                    }
                                    JoinOutcome::HubFull => {
                                        let err = ServerMessage::Error { reason: "capacity".into() };
                                        let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                        let _ = out_tx.send(Message::Close(None));
                                    }
                                    JoinOutcome::RoomFull => {
                                        let err = ServerMessage::Error { reason: "room_full".into() };
                                        let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                        let _ = out_tx.send(Message::Close(None));
                                    }
                                    JoinOutcome::RoleTaken => {
                                        let err = ServerMessage::Error { reason: "role_taken".into() };
                                        let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                        let _ = out_tx.send(Message::Close(None));
                                    }
                                }
                            }
                            ClientMessage::Signal { payload } => {
                                let Some((pairing_id, role)) = state.as_ref() else {
                                    debug!(?peer_addr, "signal before join");
                                    let err = ServerMessage::Error { reason: "not_joined".into() };
                                    let _ = out_tx.send(Message::Text(serde_json::to_string(&err)?.into()));
                                    let _ = out_tx.send(Message::Close(None));
                                    continue;
                                };
                                debug!(?role, bytes, "forwarding signal");
                                let _ = hub.forward(pairing_id, *role, payload);
                            }
                            ClientMessage::Leave => {
                                debug!(?peer_addr, "client requested leave");
                                break 'outer;
                            }
                        }
                    }
                    Message::Binary(bytes) => {
                        // Out of scope: relay only speaks JSON text frames.
                        debug!(?peer_addr, len = bytes.len(), "ignoring binary frame");
                    }
                    Message::Ping(p) => {
                        if out_tx.send(Message::Pong(p)).is_err() {
                            break 'outer;
                        }
                    }
                    Message::Pong(_) => {}
                    Message::Close(_) => {
                        debug!(?peer_addr, "close frame received");
                        break 'outer;
                    }
                    // Catch-all for any future / non-public variants (e.g. raw `Frame`).
                    _ => {}
                }
            }
        }
    }

    // Drain any remaining outbound messages best-effort, then close the socket.
    while let Ok(m) = out_rx.try_recv() {
        let _ = ws_tx.send(m).await;
    }
    let _ = ws_tx.send(Message::Close(None)).await;
    let _ = ws_tx.close().await;

    if let Some((pairing_id, role)) = state {
        hub.leave(&pairing_id, role);
        debug!(?peer_addr, ?role, "session closed; peer notified");
    } else {
        debug!(?peer_addr, "session closed before join");
    }

    Ok(())
}

#[cfg(test)]
mod integration_tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::connect_async;
    use tokio_tungstenite::tungstenite::Message as WsMessage;

    async fn boot(max_rooms: usize) -> (SocketAddr, tokio::sync::oneshot::Sender<()>) {
        let cfg = Config {
            bind: "127.0.0.1:0".parse().unwrap(),
            max_rooms,
            idle_timeout: Duration::from_secs(60),
        };
        let server = Server::new(cfg).await.expect("bind");
        let addr = server.local_addr();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = server
                .run(async move {
                    let _ = shutdown_rx.await;
                })
                .await;
        });
        (addr, shutdown_tx)
    }

    fn ws_url(addr: SocketAddr) -> String {
        format!("ws://{}/", addr)
    }

    async fn read_text<S>(
        ws: &mut tokio_tungstenite::WebSocketStream<S>,
    ) -> serde_json::Value
    where
        S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    {
        loop {
            let frame = ws.next().await.expect("frame").expect("ok frame");
            match frame {
                WsMessage::Text(t) => return serde_json::from_str(&t).expect("json"),
                WsMessage::Ping(p) => {
                    ws.send(WsMessage::Pong(p)).await.unwrap();
                }
                WsMessage::Pong(_) => {}
                other => panic!("unexpected frame: {:?}", other),
            }
        }
    }

    #[tokio::test]
    async fn signal_round_trip() {
        let (addr, _shutdown) = boot(16).await;

        let (mut a, _) = connect_async(ws_url(addr)).await.expect("connect a");
        let (mut b, _) = connect_async(ws_url(addr)).await.expect("connect b");

        a.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"abc","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let ack_a = read_text(&mut a).await;
        assert_eq!(ack_a["type"], "joined");
        assert_eq!(ack_a["role"], "initiator");

        b.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"abc","role":"responder"}"#.into(),
        ))
        .await
        .unwrap();
        let ack_b = read_text(&mut b).await;
        assert_eq!(ack_b["type"], "joined");
        assert_eq!(ack_b["role"], "responder");

        // Send a "signal" from initiator to responder.
        a.send(WsMessage::Text(
            r#"{"type":"signal","payload":{"sdp":"opaque-blob"}}"#.into(),
        ))
        .await
        .unwrap();

        let received = read_text(&mut b).await;
        assert_eq!(received["type"], "signal");
        assert_eq!(received["from"], "initiator");
        assert_eq!(received["payload"]["sdp"], "opaque-blob");

        // And a return signal from responder to initiator.
        b.send(WsMessage::Text(
            r#"{"type":"signal","payload":"answer-bytes"}"#.into(),
        ))
        .await
        .unwrap();
        let echo = read_text(&mut a).await;
        assert_eq!(echo["type"], "signal");
        assert_eq!(echo["from"], "responder");
        assert_eq!(echo["payload"], "answer-bytes");

        let _ = a.close(None).await;
        let _ = b.close(None).await;
    }

    #[tokio::test]
    async fn third_joiner_capacity_error() {
        // max_rooms = 1 forces a "capacity" error on the second pairingId.
        let (addr, _shutdown) = boot(1).await;

        let (mut a, _) = connect_async(ws_url(addr)).await.unwrap();
        a.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"first","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let ack_a = read_text(&mut a).await;
        assert_eq!(ack_a["type"], "joined");

        let (mut b, _) = connect_async(ws_url(addr)).await.unwrap();
        b.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"second","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let err_b = read_text(&mut b).await;
        assert_eq!(err_b["type"], "error");
        assert_eq!(err_b["reason"], "capacity");
    }

    #[tokio::test]
    async fn third_joiner_to_full_room_rejected() {
        let (addr, _shutdown) = boot(16).await;

        let (mut a, _) = connect_async(ws_url(addr)).await.unwrap();
        let (mut b, _) = connect_async(ws_url(addr)).await.unwrap();
        let (mut c, _) = connect_async(ws_url(addr)).await.unwrap();

        a.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"abc","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut a).await;

        b.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"abc","role":"responder"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut b).await;

        c.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"abc","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let err_c = read_text(&mut c).await;
        assert_eq!(err_c["type"], "error");
        assert_eq!(err_c["reason"], "room_full");
    }

    #[tokio::test]
    async fn leave_emits_peer_gone() {
        let (addr, _shutdown) = boot(16).await;

        let (mut a, _) = connect_async(ws_url(addr)).await.unwrap();
        let (mut b, _) = connect_async(ws_url(addr)).await.unwrap();

        a.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"xyz","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut a).await;

        b.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"xyz","role":"responder"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut b).await;

        a.send(WsMessage::Text(r#"{"type":"leave"}"#.into()))
            .await
            .unwrap();

        let gone = read_text(&mut b).await;
        assert_eq!(gone["type"], "peerGone");
    }

    #[tokio::test]
    async fn disconnect_emits_peer_gone() {
        let (addr, _shutdown) = boot(16).await;

        let (mut a, _) = connect_async(ws_url(addr)).await.unwrap();
        let (mut b, _) = connect_async(ws_url(addr)).await.unwrap();

        a.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"discon","role":"initiator"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut a).await;

        b.send(WsMessage::Text(
            r#"{"type":"join","pairingId":"discon","role":"responder"}"#.into(),
        ))
        .await
        .unwrap();
        let _ = read_text(&mut b).await;

        // Drop a's socket without sending leave.
        drop(a);

        let gone = read_text(&mut b).await;
        assert_eq!(gone["type"], "peerGone");
    }

    #[tokio::test]
    async fn signal_before_join_errors() {
        let (addr, _shutdown) = boot(16).await;
        let (mut a, _) = connect_async(ws_url(addr)).await.unwrap();
        a.send(WsMessage::Text(
            r#"{"type":"signal","payload":"x"}"#.into(),
        ))
        .await
        .unwrap();
        let err = read_text(&mut a).await;
        assert_eq!(err["type"], "error");
        assert_eq!(err["reason"], "not_joined");
    }
}
