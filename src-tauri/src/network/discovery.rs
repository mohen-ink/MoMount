use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::Context;
use chrono::Utc;
use get_if_addrs::{get_if_addrs, IfAddr};
use socket2::{Domain, Protocol, SockRef, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinSet;

use crate::config;
use crate::models::{DiscoveryBeacon, ManualPeerConfig, PeerView, PersistedConfig, RemoteShareView};
use crate::network::control_api;
use crate::platform;

pub const DISCOVERY_PORT: u16 = 45820;
pub const MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(239, 255, 77, 79);
const BEACON_INTERVAL: Duration = Duration::from_secs(3);
const INFO_DEBOUNCE: Duration = Duration::from_secs(3);
const PEER_OFFLINE_AFTER: Duration = Duration::from_secs(12);
const PEER_REMOVE_AFTER: Duration = Duration::from_secs(30);
const MANUAL_POLL_INTERVAL: Duration = Duration::from_secs(5);
const EXPIRY_CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Event emitted whenever a peer is discovered or refreshed via LAN beacon or manual polling.
#[derive(Debug, Clone)]
pub struct PeerDiscoveredEvent {
    pub device_id: String,
    pub ip: String,
    pub control_port: u16,
    pub shares: Vec<RemoteShareView>,
}

/// Provides local device metadata for outgoing discovery beacons.
pub trait DiscoveryBeaconSource: Send + Sync + 'static {
    fn current_beacon(&self) -> DiscoveryBeacon;
    fn own_device_id(&self) -> String;
}

type StateChangedCallback = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone)]
struct TrackedPeer {
    view: PeerView,
    last_lan_beacon_at: Option<Instant>,
    last_manual_success_at: Option<Instant>,
    last_info_fetch_at: Option<Instant>,
    last_beacon_share_count: Option<usize>,
}

/// Manages LAN UDP multicast/broadcast peer discovery and manual cross-subnet peer polling.
pub struct DiscoveryService {
    beacon_source: Arc<dyn DiscoveryBeaconSource>,
    config_store: Arc<Mutex<PersistedConfig>>,
    peers: Arc<RwLock<HashMap<String, TrackedPeer>>>,
    in_flight_fetches: Arc<Mutex<HashSet<String>>>,
    recent_incoming_probes: Arc<Mutex<HashMap<String, Instant>>>,
    event_tx: broadcast::Sender<PeerDiscoveredEvent>,
    probe_tx: mpsc::Sender<()>,
    on_changed: StateChangedCallback,
}

impl DiscoveryService {
    /// Starts background UDP discovery, manual peer polling, and peer expiration tasks.
    pub fn start(
        beacon_source: Arc<dyn DiscoveryBeaconSource>,
        config_store: Arc<Mutex<PersistedConfig>>,
        on_changed: StateChangedCallback,
    ) -> Arc<Self> {
        let (event_tx, _) = broadcast::channel(64);
        let (probe_tx, probe_rx) = mpsc::channel(16);

        let peers = Arc::new(RwLock::new(HashMap::new()));
        {
            let cfg = config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let mut map = peers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for mp in &cfg.manual_peers {
                if let Some(ref dev_id) = mp.device_id {
                    if !dev_id.trim().is_empty() {
                        map.insert(
                            dev_id.clone(),
                            TrackedPeer {
                                view: PeerView {
                                    device_id: dev_id.clone(),
                                    device_name: mp
                                        .label
                                        .clone()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or_else(|| mp.host.clone()),
                                    ip: mp.host.clone(),
                                    control_port: mp.control_port,
                                    online: false,
                                    is_manual: true,
                                    last_seen_ms: 0,
                                    shares: Vec::new(),
                                },
                                last_lan_beacon_at: None,
                                last_manual_success_at: None,
                                last_info_fetch_at: None,
                                last_beacon_share_count: None,
                            },
                        );
                    }
                }
            }
        }

        let service = Arc::new(Self {
            beacon_source,
            config_store,
            peers,
            in_flight_fetches: Arc::new(Mutex::new(HashSet::new())),
            recent_incoming_probes: Arc::new(Mutex::new(HashMap::new())),
            event_tx,
            probe_tx,
            on_changed,
        });

        let svc_udp = Arc::clone(&service);
        tokio::spawn(async move {
            svc_udp.run_udp_loop(probe_rx).await;
        });

        let svc_manual = Arc::clone(&service);
        tokio::spawn(async move {
            svc_manual.run_manual_poll_loop().await;
        });

        let svc_expire = Arc::clone(&service);
        tokio::spawn(async move {
            svc_expire.run_expiry_loop().await;
        });

        service
    }

    #[cfg(test)]
    pub(crate) fn new_idle_for_test(
        beacon_source: Arc<dyn DiscoveryBeaconSource>,
        config_store: Arc<Mutex<PersistedConfig>>,
        on_changed: StateChangedCallback,
    ) -> Arc<Self> {
        let (event_tx, _) = broadcast::channel(16);
        let (probe_tx, _probe_rx) = mpsc::channel(4);
        Arc::new(Self {
            beacon_source,
            config_store,
            peers: Arc::new(RwLock::new(HashMap::new())),
            in_flight_fetches: Arc::new(Mutex::new(HashSet::new())),
            recent_incoming_probes: Arc::new(Mutex::new(HashMap::new())),
            event_tx,
            probe_tx,
            on_changed,
        })
    }

    /// Subscribes to `PeerDiscoveredEvent` updates for auto-reconnect matching.
    pub fn subscribe(&self) -> broadcast::Receiver<PeerDiscoveredEvent> {
        self.event_tx.subscribe()
    }

    /// Triggers an immediate discovery broadcast and manual peer refresh.
    pub fn trigger_probe(&self) {
        let _ = self.probe_tx.try_send(());
        let svc = self.clone_refs();
        tokio::spawn(async move {
            svc.poll_manual_peers_once().await;
        });
    }

    /// Returns a snapshot list of known discovered and manual peers sorted by name/IP.
    pub fn list_peers(&self) -> Vec<PeerView> {
        let guard = self
            .peers
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut list: Vec<PeerView> = guard.values().map(|p| p.view.clone()).collect();
        list.sort_by(|a, b| {
            b.online
                .cmp(&a.online)
                .then_with(|| a.device_name.to_lowercase().cmp(&b.device_name.to_lowercase()))
                .then_with(|| a.ip.cmp(&b.ip))
        });
        list
    }

    /// Validates connectivity to a manual peer host/port, persists it, and adds it to the peer table.
    pub async fn add_manual_peer(&self, host: String, port: Option<u16>) -> anyhow::Result<PeerView> {
        let trimmed_host = host.trim().to_string();
        anyhow::ensure!(!trimmed_host.is_empty(), "请输入有效的 IP 地址或主机名");
        let control_port = port.filter(|&p| p > 0).unwrap_or(45821);

        let info = control_api::fetch_peer_info(&trimmed_host, control_port)
            .await
            .with_context(|| {
                format!("无法连接到 {trimmed_host}:{control_port}，请确认对方已启动 MoMount 且防火墙已放行端口 {control_port}")
            })?;

        let own_id = self.beacon_source.own_device_id();
        if info.device_id == own_id {
            anyhow::bail!("不能添加本机作为远程设备");
        }

        {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.manual_peers.retain(|p| {
                p.device_id.as_deref() != Some(info.device_id.as_str())
                    && !(p.host.eq_ignore_ascii_case(&trimmed_host) && p.control_port == control_port)
            });
            cfg.manual_peers.push(ManualPeerConfig {
                device_id: Some(info.device_id.clone()),
                host: trimmed_host.clone(),
                control_port,
                label: Some(info.device_name.clone()),
            });
            config::save_config(&cfg)?;
        }

        let view = PeerView {
            device_id: info.device_id.clone(),
            device_name: info.device_name.clone(),
            ip: trimmed_host.clone(),
            control_port,
            online: true,
            is_manual: true,
            last_seen_ms: Utc::now().timestamp_millis(),
            shares: info.shares.clone(),
        };

        {
            let mut map = self
                .peers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let prev_lan = map
                .get(&info.device_id)
                .and_then(|existing| existing.last_lan_beacon_at);
            let prev_count = map
                .get(&info.device_id)
                .and_then(|existing| existing.last_beacon_share_count);
            map.insert(
                info.device_id.clone(),
                TrackedPeer {
                    view: view.clone(),
                    last_lan_beacon_at: prev_lan,
                    last_manual_success_at: Some(Instant::now()),
                    last_info_fetch_at: Some(Instant::now()),
                    last_beacon_share_count: prev_count,
                },
            );
        }

        let _ = self.event_tx.send(PeerDiscoveredEvent {
            device_id: info.device_id,
            ip: trimmed_host,
            control_port,
            shares: info.shares,
        });
        (self.on_changed)();

        Ok(view)
    }

    /// Removes a manual peer by `device_id`.
    pub fn remove_manual_peer(&self, device_id: &str) -> anyhow::Result<()> {
        {
            let mut cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.manual_peers
                .retain(|p| p.device_id.as_deref() != Some(device_id));
            config::save_config(&cfg)?;
        }

        let changed = {
            let mut map = self
                .peers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = map.get_mut(device_id) {
                let recently_seen_on_lan = entry
                    .last_lan_beacon_at
                    .is_some_and(|t| t.elapsed() <= PEER_OFFLINE_AFTER);
                if recently_seen_on_lan {
                    entry.view.is_manual = false;
                } else {
                    map.remove(device_id);
                }
                true
            } else {
                false
            }
        };

        if changed {
            (self.on_changed)();
        }
        Ok(())
    }

    /// Reciprocally probes a peer that contacted our local control API, so asymmetric LAN UDP
    /// (e.g. one-way multicast/broadcast loss or multi-NIC VPN/TUN routing) still discovers both sides.
    pub fn note_incoming_peer(&self, ip: IpAddr) {
        let normalized = match ip {
            IpAddr::V6(v6) => v6
                .to_ipv4_mapped()
                .map(IpAddr::V4)
                .unwrap_or(IpAddr::V6(v6)),
            other => other,
        };
        if normalized.is_loopback() || normalized.is_unspecified() {
            return;
        }
        let remote_ip = normalized.to_string();
        let now = Instant::now();

        {
            let mut probes = self
                .recent_incoming_probes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            probes.retain(|_, seen| now.saturating_duration_since(*seen) < Duration::from_secs(60));
            if let Some(prev) = probes.get(&remote_ip) {
                if now.saturating_duration_since(*prev) < INFO_DEBOUNCE {
                    return;
                }
            }
            probes.insert(remote_ip.clone(), now);
        }

        let control_port = self
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .settings
            .control_port;
        let port = if control_port > 0 { control_port } else { 45821 };

        let svc = self.clone_refs();
        tokio::spawn(async move {
            match control_api::fetch_peer_info(&remote_ip, port).await {
                Ok(info) => {
                    if info.device_id != svc.beacon_source.own_device_id() {
                        svc.apply_peer_info(info, remote_ip, port, false, None);
                    }
                }
                Err(err) => {
                    tracing::debug!("reciprocal peer probe failed for {remote_ip}:{port}: {err}");
                }
            }
        });
    }

    fn clone_refs(&self) -> Self {
        Self {
            beacon_source: Arc::clone(&self.beacon_source),
            config_store: Arc::clone(&self.config_store),
            peers: Arc::clone(&self.peers),
            in_flight_fetches: Arc::clone(&self.in_flight_fetches),
            recent_incoming_probes: Arc::clone(&self.recent_incoming_probes),
            event_tx: self.event_tx.clone(),
            probe_tx: self.probe_tx.clone(),
            on_changed: Arc::clone(&self.on_changed),
        }
    }

    async fn run_udp_loop(&self, mut probe_rx: mpsc::Receiver<()>) {
        let socket = match create_discovery_socket() {
            Ok(sock) => Arc::new(sock),
            Err(err) => {
                tracing::error!("failed to bind UDP discovery socket on port {DISCOVERY_PORT}: {err}");
                return;
            }
        };

        tracing::info!("UDP discovery listening on 0.0.0.0:{DISCOVERY_PORT}");
        self.send_beacon(&socket).await;

        let mut beacon_tick = tokio::time::interval(BEACON_INTERVAL);
        beacon_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut buf = vec![0u8; 8192];

        loop {
            tokio::select! {
                _ = beacon_tick.tick() => {
                    self.send_beacon(&socket).await;
                }
                Some(_) = probe_rx.recv() => {
                    self.send_beacon(&socket).await;
                }
                recv_res = socket.recv_from(&mut buf) => {
                    match recv_res {
                        Ok((len, src_addr)) => {
                            self.handle_udp_packet(&buf[..len], src_addr.ip().to_string());
                        }
                        Err(err) => {
                            tracing::debug!("UDP discovery recv_from error: {err}");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    }
                }
            }
        }
    }

    async fn send_beacon(&self, socket: &UdpSocket) {
        let beacon = self.beacon_source.current_beacon();
        let Ok(payload) = serde_json::to_vec(&beacon) else {
            return;
        };

        let multicast_target = SocketAddrV4::new(MULTICAST_ADDR, DISCOVERY_PORT);
        let lan_ips = usable_lan_ipv4s();
        if lan_ips.is_empty() {
            if let Err(err) = socket.send_to(&payload, multicast_target).await {
                tracing::trace!("UDP beacon send_to {multicast_target} failed: {err}");
            }
        } else {
            let sock_ref = SockRef::from(socket);
            for iface_ip in lan_ips {
                let _ = sock_ref.set_multicast_if_v4(&iface_ip);
                if let Err(err) = socket.send_to(&payload, multicast_target).await {
                    tracing::trace!("UDP multicast send via {iface_ip} failed: {err}");
                }
            }
        }

        let mut targets: Vec<SocketAddrV4> = vec![SocketAddrV4::new(Ipv4Addr::BROADCAST, DISCOVERY_PORT)];

        for bcast in directed_broadcast_addrs() {
            let addr = SocketAddrV4::new(bcast, DISCOVERY_PORT);
            if !targets.contains(&addr) {
                targets.push(addr);
            }
        }

        for target in targets {
            if let Err(err) = socket.send_to(&payload, target).await {
                tracing::trace!("UDP beacon send_to {target} failed: {err}");
            }
        }
    }

    fn handle_udp_packet(&self, data: &[u8], remote_ip: String) {
        let Ok(beacon) = serde_json::from_slice::<DiscoveryBeacon>(data) else {
            return;
        };
        if beacon.v != 1 || beacon.device_id.trim().is_empty() || beacon.control_port == 0 {
            return;
        }
        if beacon.device_id == self.beacon_source.own_device_id() {
            return;
        }

        let now = Instant::now();
        let now_ms = Utc::now().timestamp_millis();
        let mut should_fetch = false;

        {
            let mut map = self
                .peers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if let Some(entry) = map.get_mut(&beacon.device_id) {
                let manual_fresh = entry
                    .last_manual_success_at
                    .is_some_and(|t| t.elapsed() <= Duration::from_secs(8));
                let ip_changed = entry.view.ip != remote_ip && !manual_fresh;
                let port_changed = entry.view.control_port != beacon.control_port;
                let count_changed = entry.last_beacon_share_count != Some(beacon.share_count);
                let debounce_elapsed = entry
                    .last_info_fetch_at
                    .is_none_or(|t| t.elapsed() >= INFO_DEBOUNCE);

                entry.last_lan_beacon_at = Some(now);
                entry.last_beacon_share_count = Some(beacon.share_count);
                if entry.view.online {
                    entry.view.last_seen_ms = now_ms;
                }

                // Keep the user's explicit manual host stable while manual polling is succeeding.
                let manual_different_ip = manual_fresh && entry.view.ip != remote_ip;
                if !manual_different_ip
                    && (!entry.view.online
                        || ip_changed
                        || port_changed
                        || count_changed
                        || debounce_elapsed)
                {
                    should_fetch = true;
                }
            } else {
                should_fetch = true;
            }
        }

        if !should_fetch {
            return;
        }

        {
            let mut in_flight = self
                .in_flight_fetches
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !in_flight.insert(beacon.device_id.clone()) {
                return;
            }
        }

        let svc = self.clone_refs();
        tokio::spawn(async move {
            let res = control_api::fetch_peer_info(&remote_ip, beacon.control_port).await;
            {
                let mut in_flight = svc
                    .in_flight_fetches
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                in_flight.remove(&beacon.device_id);
            }

            if let Ok(info) = res {
                svc.apply_peer_info(info, remote_ip, beacon.control_port, false, Some(beacon.share_count));
            } else if let Err(err) = res {
                tracing::debug!(
                    "fetch_peer_info failed for discovered peer {} ({remote_ip}:{}): {err}",
                    beacon.device_id,
                    beacon.control_port
                );
            }
        });
    }

    async fn run_manual_poll_loop(&self) {
        let mut tick = tokio::time::interval(MANUAL_POLL_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tick.tick().await;
            self.poll_manual_peers_once().await;
        }
    }

    async fn poll_manual_peers_once(&self) {
        let targets: Vec<ManualPeerConfig> = {
            let cfg = self
                .config_store
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            cfg.manual_peers.clone()
        };

        if targets.is_empty() {
            return;
        }

        let mut join_set = JoinSet::new();
        for mp in targets {
            join_set.spawn(async move {
                let res = control_api::fetch_peer_info(&mp.host, mp.control_port).await;
                (mp, res)
            });
        }

        while let Some(joined) = join_set.join_next().await {
            let Ok((mp, res)) = joined else {
                continue;
            };
            match res {
                Ok(info) => {
                    if info.device_id == self.beacon_source.own_device_id() {
                        continue;
                    }
                    if mp.device_id.as_deref() != Some(info.device_id.as_str()) {
                        let mut cfg = self
                            .config_store
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner());
                        if let Some(item) = cfg.manual_peers.iter_mut().find(|item| {
                            item.host.eq_ignore_ascii_case(&mp.host)
                                && item.control_port == mp.control_port
                        }) {
                            item.device_id = Some(info.device_id.clone());
                            item.label = Some(info.device_name.clone());
                            let _ = config::save_config(&cfg);
                        }
                    }
                    self.apply_peer_info(info, mp.host, mp.control_port, true, None);
                }
                Err(_) => {
                    if let Some(dev_id) = mp.device_id {
                        let mut changed = false;
                        {
                            let mut map = self
                                .peers
                                .write()
                                .unwrap_or_else(|poisoned| poisoned.into_inner());
                            if let Some(entry) = map.get_mut(&dev_id) {
                                let lan_fresh = entry
                                    .last_lan_beacon_at
                                    .is_some_and(|t| t.elapsed() <= PEER_OFFLINE_AFTER);
                                if !lan_fresh && entry.view.online {
                                    entry.view.online = false;
                                    changed = true;
                                }
                            }
                        }
                        if changed {
                            (self.on_changed)();
                        }
                    }
                }
            }
        }
    }

    fn apply_peer_info(
        &self,
        info: crate::models::PeerInfoResponse,
        ip: String,
        control_port: u16,
        from_manual: bool,
        beacon_share_count: Option<usize>,
    ) {
        let now = Instant::now();
        let now_ms = Utc::now().timestamp_millis();
        let is_manual = from_manual || self.is_device_manual(&info.device_id);

        let mut visible_changed = false;
        {
            let mut map = self
                .peers
                .write()
                .unwrap_or_else(|poisoned| poisoned.into_inner());

            let next_view = PeerView {
                device_id: info.device_id.clone(),
                device_name: info.device_name,
                ip: ip.clone(),
                control_port,
                online: true,
                is_manual,
                last_seen_ms: now_ms,
                shares: info.shares.clone(),
            };

            if let Some(existing) = map.get_mut(&info.device_id) {
                if existing.view.device_name != next_view.device_name
                    || existing.view.ip != next_view.ip
                    || existing.view.control_port != next_view.control_port
                    || existing.view.online != next_view.online
                    || existing.view.is_manual != next_view.is_manual
                    || existing.view.shares != next_view.shares
                {
                    visible_changed = true;
                }
                existing.view = next_view;
                existing.last_info_fetch_at = Some(now);
                if from_manual {
                    existing.last_manual_success_at = Some(now);
                } else {
                    existing.last_lan_beacon_at = Some(now);
                    if let Some(count) = beacon_share_count {
                        existing.last_beacon_share_count = Some(count);
                    }
                }
            } else {
                visible_changed = true;
                map.insert(
                    info.device_id.clone(),
                    TrackedPeer {
                        view: next_view,
                        last_lan_beacon_at: if from_manual { None } else { Some(now) },
                        last_manual_success_at: if from_manual { Some(now) } else { None },
                        last_info_fetch_at: Some(now),
                        last_beacon_share_count: beacon_share_count,
                    },
                );
            }
        }

        let _ = self.event_tx.send(PeerDiscoveredEvent {
            device_id: info.device_id,
            ip,
            control_port,
            shares: info.shares,
        });

        if visible_changed {
            (self.on_changed)();
        }
    }

    fn is_device_manual(&self, device_id: &str) -> bool {
        let cfg = self
            .config_store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        cfg.manual_peers
            .iter()
            .any(|p| p.device_id.as_deref() == Some(device_id))
    }

    async fn run_expiry_loop(&self) {
        let mut tick = tokio::time::interval(EXPIRY_CHECK_INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        loop {
            tick.tick().await;
            let mut changed = false;

            {
                let mut map = self
                    .peers
                    .write()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let mut to_remove = Vec::new();

                for (device_id, entry) in map.iter_mut() {
                    if entry.view.is_manual {
                        continue;
                    }
                    let Some(last_seen) = entry.last_lan_beacon_at else {
                        continue;
                    };
                    let elapsed = last_seen.elapsed();
                    if elapsed > PEER_REMOVE_AFTER {
                        to_remove.push(device_id.clone());
                    } else if elapsed > PEER_OFFLINE_AFTER && entry.view.online {
                        entry.view.online = false;
                        changed = true;
                    }
                }

                for id in to_remove {
                    map.remove(&id);
                    changed = true;
                }
            }

            if changed {
                (self.on_changed)();
            }
        }
    }
}

fn create_discovery_socket() -> anyhow::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .context("failed to create UDP socket")?;
    socket
        .set_reuse_address(true)
        .context("failed to set SO_REUSEADDR")?;
    #[cfg(unix)]
    let _ = socket.set_reuse_port(true);
    socket
        .set_broadcast(true)
        .context("failed to set SO_BROADCAST")?;
    let _ = socket.set_multicast_loop_v4(false);

    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, DISCOVERY_PORT);
    socket
        .bind(&bind_addr.into())
        .with_context(|| format!("failed to bind UDP socket on {bind_addr}"))?;

    if let Err(err) = socket.join_multicast_v4(&MULTICAST_ADDR, &Ipv4Addr::UNSPECIFIED) {
        tracing::warn!("join_multicast_v4 on UNSPECIFIED failed: {err}");
    }

    for ip in usable_lan_ipv4s() {
        let _ = socket.join_multicast_v4(&MULTICAST_ADDR, &ip);
    }

    socket
        .set_nonblocking(true)
        .context("failed to set UDP socket nonblocking")?;
    let std_sock: std::net::UdpSocket = socket.into();
    UdpSocket::from_std(std_sock).context("failed to wrap UdpSocket in tokio")
}

fn usable_lan_ipv4s() -> Vec<Ipv4Addr> {
    let Ok(ifaces) = get_if_addrs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for iface in ifaces {
        if let IfAddr::V4(v4) = iface.addr {
            if platform::is_usable_lan_ipv4(v4.ip) && !out.contains(&v4.ip) {
                out.push(v4.ip);
            }
        }
    }
    out
}

fn directed_broadcast_addrs() -> Vec<Ipv4Addr> {
    let Ok(ifaces) = get_if_addrs() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for iface in ifaces {
        if let IfAddr::V4(v4) = iface.addr {
            let ip = v4.ip;
            if !platform::is_usable_lan_ipv4(ip) {
                continue;
            }
            let ip_u32 = u32::from(ip);
            let mask_u32 = u32::from(v4.netmask);
            if mask_u32 != 0 && mask_u32 != u32::MAX {
                let bcast = Ipv4Addr::from(ip_u32 | !mask_u32);
                if !out.contains(&bcast) {
                    out.push(bcast);
                }
            }
        }
    }
    out
}
