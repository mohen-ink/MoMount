use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Context;
use axum::extract::{ConnectInfo, Path, State};
use axum::http::Extensions;
use axum::routing::{get, post};
use axum::{Json, Router};
use rand::RngCore;
use tokio::task::JoinHandle;

use crate::crypto;
use crate::models::{
    ChallengeResponse, PeerInfoResponse, PingResponse, RemoteShareView, VerifyRequest,
    VerifyResponse,
};

const MAX_NONCES: usize = 256;
const NONCE_TTL: Duration = Duration::from_secs(30);
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_millis(1200);
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_millis(2200);
const WATCHDOG_CONNECT_TIMEOUT: Duration = Duration::from_millis(900);
const WATCHDOG_REQUEST_TIMEOUT: Duration = Duration::from_millis(1000);

/// Abstraction over local device identity and active shares exposed via the LAN control API.
pub trait LocalShareLookup: Send + Sync + 'static {
    fn device_identity(&self) -> (String, String);
    fn running_remote_views(&self) -> Vec<RemoteShareView>;
    fn get_share_password(&self, share_id: &str) -> Option<String>;
    fn is_share_online(&self, share_id: &str) -> bool;
}

#[derive(Default)]
struct NonceStore {
    entries: HashMap<String, Instant>,
}

impl NonceStore {
    fn prune_expired(&mut self, now: Instant) {
        self.entries
            .retain(|_, created_at| now.saturating_duration_since(*created_at) <= NONCE_TTL);
    }

    fn issue(&mut self) -> String {
        let now = Instant::now();
        self.prune_expired(now);

        while self.entries.len() >= MAX_NONCES {
            if let Some(oldest_key) = self
                .entries
                .iter()
                .min_by_key(|(_, created_at)| *created_at)
                .map(|(k, _)| k.clone())
            {
                self.entries.remove(&oldest_key);
            } else {
                break;
            }
        }

        let mut raw = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut raw);
        let mut nonce = String::with_capacity(64);
        for byte in raw {
            use std::fmt::Write as _;
            let _ = write!(&mut nonce, "{byte:02x}");
        }

        self.entries.insert(nonce.clone(), now);
        nonce
    }

    fn consume(&mut self, nonce: &str) -> bool {
        let now = Instant::now();
        self.prune_expired(now);
        let Some(created_at) = self.entries.remove(nonce.trim()) else {
            return false;
        };
        now.saturating_duration_since(created_at) <= NONCE_TTL
    }
}

pub type PeerSeenCallback = Arc<dyn Fn(IpAddr) + Send + Sync>;

#[derive(Clone)]
struct ControlServerState {
    provider: Arc<dyn LocalShareLookup>,
    nonces: Arc<Mutex<NonceStore>>,
    on_peer_seen: Option<PeerSeenCallback>,
}

/// Builds the Axum router for the MoMount LAN Control API (`/api/v1/*`).
pub fn build_router(provider: Arc<dyn LocalShareLookup>) -> Router {
    build_router_with_peer_hook(provider, None)
}

fn build_router_with_peer_hook(
    provider: Arc<dyn LocalShareLookup>,
    on_peer_seen: Option<PeerSeenCallback>,
) -> Router {
    let state = ControlServerState {
        provider,
        nonces: Arc::new(Mutex::new(NonceStore::default())),
        on_peer_seen,
    };

    Router::new()
        .route("/api/v1/ping", get(handle_ping))
        .route("/api/v1/info", get(handle_info))
        .route("/api/v1/challenge", post(handle_challenge))
        .route("/api/v1/shares/{share_id}/verify", post(handle_verify))
        .with_state(state)
}

/// Binds and spawns the Axum control API HTTP server on `bind_addr`.
pub async fn start_control_server(
    bind_addr: SocketAddr,
    provider: Arc<dyn LocalShareLookup>,
) -> anyhow::Result<(SocketAddr, JoinHandle<()>)> {
    start_control_server_with_peer_hook(bind_addr, provider, None).await
}

/// Binds and spawns the Axum control API HTTP server with an optional callback notified of incoming peer IPs.
pub async fn start_control_server_with_peer_hook(
    bind_addr: SocketAddr,
    provider: Arc<dyn LocalShareLookup>,
    on_peer_seen: Option<PeerSeenCallback>,
) -> anyhow::Result<(SocketAddr, JoinHandle<()>)> {
    let listener = tokio::net::TcpListener::bind(bind_addr)
        .await
        .with_context(|| format!("failed to bind control API listener on {bind_addr}"))?;
    let local_addr = listener
        .local_addr()
        .context("failed to read control API local_addr")?;
    let router = build_router_with_peer_hook(provider, on_peer_seen);

    let handle = tokio::spawn(async move {
        if let Err(err) =
            axum::serve(listener, router.into_make_service_with_connect_info::<SocketAddr>()).await
        {
            tracing::error!("control API server exited with error: {err}");
        }
    });

    Ok((local_addr, handle))
}

// Keep HTTP routing and serialization covered when the test runner denies bind(2).
#[cfg(test)]
thread_local! {
    static TEST_ROUTER: std::cell::RefCell<Option<Router>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
pub(crate) async fn test_server(
    provider: Arc<dyn LocalShareLookup>,
) -> (u16, Option<JoinHandle<()>>) {
    let addr = SocketAddr::from(([127, 0, 0, 1], 0));
    match start_control_server(addr, provider.clone()).await {
        Ok((addr, task)) => (addr.port(), Some(task)),
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::PermissionDenied) =>
        {
            TEST_ROUTER.with(|slot| slot.replace(Some(build_router(provider))));
            (0, None)
        }
        Err(e) => panic!("start test server: {e}"),
    }
}

async fn send(request: reqwest::RequestBuilder) -> anyhow::Result<reqwest::Response> {
    #[cfg(test)]
    if let Some(router) = TEST_ROUTER.with(|slot| slot.borrow().clone()) {
        use tower::ServiceExt;
        let req: axum::http::Request<reqwest::Body> = request.build()?.try_into()?;
        assert_eq!(req.uri().authority().unwrap().as_str(), "127.0.0.1:0");
        let response = router.oneshot(req).await?;
        let (parts, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, 1024 * 1024).await?;
        return Ok(axum::http::Response::from_parts(parts, bytes).into());
    }
    Ok(request.send().await?)
}

fn notify_peer_from_extensions(state: &ControlServerState, extensions: &Extensions) {
    let Some(ref cb) = state.on_peer_seen else {
        return;
    };
    if let Some(ConnectInfo(addr)) = extensions.get::<ConnectInfo<SocketAddr>>() {
        if !addr.ip().is_loopback() && !addr.ip().is_unspecified() {
            cb(addr.ip());
        }
    }
}

async fn handle_ping(
    State(state): State<ControlServerState>,
    extensions: Extensions,
) -> Json<PingResponse> {
    notify_peer_from_extensions(&state, &extensions);
    let (device_id, _) = state.provider.device_identity();
    Json(PingResponse {
        ok: true,
        device_id,
    })
}

async fn handle_info(
    State(state): State<ControlServerState>,
    extensions: Extensions,
) -> Json<PeerInfoResponse> {
    notify_peer_from_extensions(&state, &extensions);
    let (device_id, device_name) = state.provider.device_identity();
    let shares = state.provider.running_remote_views();
    Json(PeerInfoResponse {
        device_id,
        device_name,
        app_version: env!("CARGO_PKG_VERSION").to_string(),
        shares,
    })
}

async fn handle_challenge(State(state): State<ControlServerState>) -> Json<ChallengeResponse> {
    let nonce = {
        let mut guard = state
            .nonces
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.issue()
    };
    Json(ChallengeResponse { nonce })
}

async fn handle_verify(
    State(state): State<ControlServerState>,
    Path(share_id): Path<String>,
    Json(req): Json<VerifyRequest>,
) -> Json<VerifyResponse> {
    let nonce_valid = {
        let mut guard = state
            .nonces
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.consume(&req.nonce)
    };
    if !nonce_valid {
        return Json(VerifyResponse {
            ok: false,
            reason: Some("invalid_nonce".to_string()),
        });
    }

    if !state.provider.is_share_online(&share_id) {
        return Json(VerifyResponse {
            ok: false,
            reason: Some("share_offline".to_string()),
        });
    }

    let Some(password) = state.provider.get_share_password(&share_id) else {
        return Json(VerifyResponse {
            ok: false,
            reason: Some("share_offline".to_string()),
        });
    };

    if crypto::verify_auth_hmac(&password, &req.nonce, &share_id, &req.hmac_hex) {
        Json(VerifyResponse {
            ok: true,
            reason: None,
        })
    } else {
        Json(VerifyResponse {
            ok: false,
            reason: Some("invalid_password".to_string()),
        })
    }
}

fn default_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(DEFAULT_CONNECT_TIMEOUT)
            .timeout(DEFAULT_REQUEST_TIMEOUT)
            .build()
            .expect("build default control HTTP client")
    })
}

fn watchdog_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(WATCHDOG_CONNECT_TIMEOUT)
            .timeout(WATCHDOG_REQUEST_TIMEOUT)
            .build()
            .expect("build watchdog control HTTP client")
    })
}

fn format_base_url(ip_or_host: &str, port: u16) -> String {
    let trimmed = ip_or_host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') {
        format!("http://[{trimmed}]:{port}")
    } else {
        format!("http://{trimmed}:{port}")
    }
}

/// Pings a peer's control server (`GET /api/v1/ping`) using standard control timeouts.
pub async fn ping_peer(ip: &str, port: u16) -> anyhow::Result<PingResponse> {
    ping_with_client(default_http_client(), ip, port).await
}

/// Pings a peer's control server (`GET /api/v1/ping`) with a tight 1000ms watchdog timeout.
pub async fn ping_peer_watchdog(ip: &str, port: u16) -> anyhow::Result<PingResponse> {
    ping_with_client(watchdog_http_client(), ip, port).await
}

async fn ping_with_client(
    client: &reqwest::Client,
    ip: &str,
    port: u16,
) -> anyhow::Result<PingResponse> {
    let url = format!("{}/api/v1/ping", format_base_url(ip, port));
    let resp = send(client.get(&url))
        .await
        .with_context(|| format!("ping request to {url} failed"))?
        .error_for_status()
        .with_context(|| format!("ping endpoint {url} returned HTTP error"))?;

    resp.json::<PingResponse>()
        .await
        .with_context(|| format!("failed to decode PingResponse from {url}"))
}

/// Fetches a peer's identity and currently active shares (`GET /api/v1/info`).
pub async fn fetch_peer_info(ip: &str, port: u16) -> anyhow::Result<PeerInfoResponse> {
    let url = format!("{}/api/v1/info", format_base_url(ip, port));
    let resp = send(default_http_client().get(&url))
        .await
        .with_context(|| format!("info request to {url} failed"))?
        .error_for_status()
        .with_context(|| format!("info endpoint {url} returned HTTP error"))?;

    resp.json::<PeerInfoResponse>()
        .await
        .with_context(|| format!("failed to decode PeerInfoResponse from {url}"))
}

/// Performs challenge-response HMAC verification for a remote share password.
pub async fn verify_share_password(
    ip: &str,
    port: u16,
    share_id: &str,
    password: &str,
) -> anyhow::Result<VerifyResponse> {
    let base = format_base_url(ip, port);
    let client = default_http_client();

    let challenge_url = format!("{base}/api/v1/challenge");
    let challenge = send(client.post(&challenge_url))
        .await
        .with_context(|| format!("challenge request to {challenge_url} failed"))?
        .error_for_status()
        .with_context(|| format!("challenge endpoint {challenge_url} returned HTTP error"))?
        .json::<ChallengeResponse>()
        .await
        .context("failed to decode ChallengeResponse")?;

    let hmac_hex = crypto::compute_auth_hmac(password, &challenge.nonce, share_id);
    let verify_url = format!("{base}/api/v1/shares/{share_id}/verify");
    let body = VerifyRequest {
        nonce: challenge.nonce,
        hmac_hex,
    };

    let resp = send(client.post(&verify_url).json(&body))
        .await
        .with_context(|| format!("verify request to {verify_url} failed"))?
        .error_for_status()
        .with_context(|| format!("verify endpoint {verify_url} returned HTTP error"))?;

    resp.json::<VerifyResponse>()
        .await
        .context("failed to decode VerifyResponse")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockLookup {
        device_id: String,
        device_name: String,
        shares: Vec<(RemoteShareView, String)>,
    }

    impl LocalShareLookup for MockLookup {
        fn device_identity(&self) -> (String, String) {
            (self.device_id.clone(), self.device_name.clone())
        }

        fn running_remote_views(&self) -> Vec<RemoteShareView> {
            self.shares
                .iter()
                .filter(|(s, _)| s.online)
                .map(|(s, _)| s.clone())
                .collect()
        }

        fn get_share_password(&self, share_id: &str) -> Option<String> {
            self.shares
                .iter()
                .find(|(s, _)| s.share_id == share_id)
                .map(|(_, pass)| pass.clone())
        }

        fn is_share_online(&self, share_id: &str) -> bool {
            self.shares
                .iter()
                .any(|(s, _)| s.share_id == share_id && s.online)
        }
    }

    #[tokio::test]
    async fn control_api_ping_info_verify_and_nonce_replay() {
        let lookup = Arc::new(MockLookup {
            device_id: "dev-local-1".to_string(),
            device_name: "TestHost".to_string(),
            shares: vec![
                (
                    RemoteShareView {
                        share_id: "share-movies".to_string(),
                        name: "Movies".to_string(),
                        read_only: true,
                        sftp_port: 45830,
                        online: true,
                    },
                    "super-secret-123".to_string(),
                ),
                (
                    RemoteShareView {
                        share_id: "share-offline".to_string(),
                        name: "Paused".to_string(),
                        read_only: false,
                        sftp_port: 45831,
                        online: false,
                    },
                    "offline-pass".to_string(),
                ),
            ],
        });

        let (port, server_handle) = test_server(lookup).await;

        let ping = ping_peer("127.0.0.1", port).await.expect("ping_peer");
        assert!(ping.ok);
        assert_eq!(ping.device_id, "dev-local-1");

        let info = fetch_peer_info("127.0.0.1", port)
            .await
            .expect("fetch_peer_info");
        assert_eq!(info.device_id, "dev-local-1");
        assert_eq!(info.device_name, "TestHost");
        assert_eq!(info.shares.len(), 1);
        assert_eq!(info.shares[0].share_id, "share-movies");
        assert_eq!(info.shares[0].sftp_port, 45830);

        let valid = verify_share_password("127.0.0.1", port, "share-movies", "super-secret-123")
            .await
            .expect("verify valid");
        assert!(valid.ok);
        assert_eq!(valid.reason, None);

        let wrong = verify_share_password("127.0.0.1", port, "share-movies", "wrong-password")
            .await
            .expect("verify wrong");
        assert!(!wrong.ok);
        assert_eq!(wrong.reason.as_deref(), Some("invalid_password"));

        let offline = verify_share_password("127.0.0.1", port, "share-offline", "offline-pass")
            .await
            .expect("verify offline");
        assert!(!offline.ok);
        assert_eq!(offline.reason.as_deref(), Some("share_offline"));

        // Explicit nonce replay test
        let client = default_http_client();
        let challenge: ChallengeResponse =
            send(client.post(format!("http://127.0.0.1:{port}/api/v1/challenge")))
                .await
                .expect("challenge")
                .json()
                .await
                .expect("decode challenge");

        let hmac_hex =
            crypto::compute_auth_hmac("super-secret-123", &challenge.nonce, "share-movies");
        let req = VerifyRequest {
            nonce: challenge.nonce.clone(),
            hmac_hex,
        };

        let url = format!("http://127.0.0.1:{port}/api/v1/shares/share-movies/verify");
        let first: VerifyResponse = send(client.post(&url).json(&req))
            .await
            .expect("first verify")
            .json()
            .await
            .expect("decode first");
        assert!(first.ok);

        let replay: VerifyResponse = send(client.post(&url).json(&req))
            .await
            .expect("replay verify")
            .json()
            .await
            .expect("decode replay");
        assert!(!replay.ok);
        assert_eq!(replay.reason.as_deref(), Some("invalid_nonce"));

        if let Some(task) = server_handle {
            task.abort();
        }
    }

    #[test]
    fn nonce_store_caps_at_256_entries() {
        let mut store = NonceStore::default();
        let mut issued = Vec::new();
        for _ in 0..300 {
            issued.push(store.issue());
        }
        assert_eq!(store.entries.len(), MAX_NONCES);
        // The oldest 44 nonces were evicted, newest 256 remain valid
        assert!(!store.consume(&issued[0]));
        assert!(store.consume(&issued[299]));
    }
}
