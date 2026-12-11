use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::TcpListener;

use crate::connection;
use crate::log;
use crate::messages::EventSender;
use crate::registry_sync::RegistrySync;
use crate::services::Services;
use crate::status::StatusBoard;

/// ServerConnectionDetails.KEY_ID.
const CONNECTION_ID_KEY: &str = "_id";

pub struct LiveFlags {
    pub replies_to_status: AtomicBool,
    pub accepts_transfers: AtomicBool,
    /// enable-legacy-status (26.4): legacy 0xFE pings are answered only when this is on.
    pub legacy_status: bool,
    /// allowed-connection-ids (26.4), split on commas, trimmed, empties dropped. Empty accepts every connection.
    pub allowed_connection_ids: Vec<String>,
}

impl LiveFlags {
    pub fn new(replies_to_status: bool, accepts_transfers: bool) -> LiveFlags {
        LiveFlags {
            replies_to_status: AtomicBool::new(replies_to_status),
            accepts_transfers: AtomicBool::new(accepts_transfers),
            legacy_status: true,
            allowed_connection_ids: Vec::new(),
        }
    }

    pub fn from_properties(properties: &crate::properties::ServerProperties) -> LiveFlags {
        LiveFlags {
            legacy_status: properties.enable_legacy_status,
            allowed_connection_ids: properties
                .allowed_connection_ids
                .split(',')
                .map(str::trim)
                .filter(|id| !id.is_empty())
                .map(str::to_owned)
                .collect(),
            ..LiveFlags::new(properties.enable_status, properties.accepts_transfers)
        }
    }

    /// DedicatedServer.acceptsConnection (26.4): with an allow list, the connection's `_id` query property must be on it.
    /// A malformed query escape throws in vanilla; the caller treats that like its own exception path.
    pub fn accepts_connection(&self, host: Option<&str>) -> Result<bool, calcite_protocol::handshake::MalformedEscape> {
        if self.allowed_connection_ids.is_empty() {
            return Ok(true);
        }
        let id = match host {
            Some(host) => calcite_protocol::handshake::query_property(host, CONNECTION_ID_KEY)?,
            None => None,
        };
        Ok(id.is_some_and(|id| self.allowed_connection_ids.contains(&id)))
    }

    pub fn replies_to_status(&self) -> bool {
        self.replies_to_status.load(Ordering::Relaxed)
    }

    pub fn accepts_transfers(&self) -> bool {
        self.accepts_transfers.load(Ordering::Relaxed)
    }
}

/// SessionKeyExchange.ServerSideFactory (26.4): the server's X25519 key pair, shared by every login until it is older
/// than the rekey period (key-rotation-period-seconds in ms; 0 rekeys for every connection).
pub struct SessionKeyFactory {
    min_rekey_millis: i64,
    current: std::sync::Mutex<(calcite_protocol::session::KeyPair, std::time::Instant)>,
}

impl SessionKeyFactory {
    pub fn new(rotation_period_seconds: i32) -> SessionKeyFactory {
        SessionKeyFactory {
            min_rekey_millis: i64::from(rotation_period_seconds) * 1000,
            current: std::sync::Mutex::new((calcite_protocol::session::KeyPair::generate(), std::time::Instant::now())),
        }
    }

    /// ServerSideFactory.createServerSide: rekeyIfNeeded, then the current key pair.
    pub fn key_pair(&self) -> calcite_protocol::session::KeyPair {
        let mut current = self.current.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let elapsed = i64::try_from(current.1.elapsed().as_millis()).unwrap_or(i64::MAX);
        if self.min_rekey_millis == 0 || elapsed > self.min_rekey_millis {
            *current = (calcite_protocol::session::KeyPair::generate(), std::time::Instant::now());
        }
        current.0.clone()
    }
}

pub struct NetworkState {
    pub session_keys: SessionKeyFactory,
    pub replies: Arc<StatusBoard>,
    pub live: Arc<LiveFlags>,
    pub online_mode: bool,
    pub prevent_proxy_connections: bool,
    pub services: Arc<Services>,
    pub log_ips: bool,
    /// server.properties network-compression-threshold; below 0 is off.
    pub compression_threshold: i32,
    pub read_timeout: Duration,
    pub rate_limit: i32,
    pub sync: Arc<RegistrySync>,
    pub events: EventSender,
    pub open: Arc<AtomicUsize>,
    pub notifier: crate::management::Notifier,
}

pub async fn accept(listener: TcpListener, state: Arc<NetworkState>) {
    let mut next_id = 0;
    loop {
        match listener.accept().await {
            Ok((stream, address)) => {
                state.open.fetch_add(1, Ordering::Relaxed);
                tokio::spawn(connection::run(
                    stream,
                    java_peer(address),
                    next_id,
                    Arc::clone(&state),
                ));
                next_id += 1;
            }
            Err(error) => log::warn(&format!("Failed to accept a connection: {error}")),
        }
    }
}

pub fn java_peer(address: SocketAddr) -> SocketAddr {
    match address {
        SocketAddr::V6(v6) => match v6.ip().to_ipv4_mapped() {
            Some(ip) => SocketAddr::new(IpAddr::V4(ip), v6.port()),
            None => address,
        },
        SocketAddr::V4(_) => address,
    }
}

pub fn bind(server_ip: &str, port: i32, backlog: i32) -> io::Result<TcpListener> {
    let port = u16::try_from(port).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("port out of range:{port}"),
        )
    })?;
    if !server_ip.is_empty() {
        let address = (server_ip, port).to_socket_addrs()?.next().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("{server_ip}: unknown host"),
            )
        })?;
        return listen(address, backlog);
    }
    listen(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)), backlog)
        .or_else(|_| listen(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)), backlog))
}

fn listen(address: SocketAddr, backlog: i32) -> io::Result<TcpListener> {
    let socket = Socket::new(
        Domain::for_address(address),
        Type::STREAM,
        Some(Protocol::TCP),
    )?;
    if address.is_ipv6() {
        socket.set_only_v6(false)?;
    }
    if cfg!(unix) {
        socket.set_reuse_address(true)?;
    }
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(backlog)?;
    TcpListener::from_std(socket.into())
}
