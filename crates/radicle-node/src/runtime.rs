pub mod handle;
#[cfg(test)]
mod liveness;

use std::collections::HashMap;
use std::convert::Infallible;
use std::fmt::Debug;
use std::path::PathBuf;
use std::str::FromStr as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::{fs, io, net, time};

#[cfg(unix)]
use std::os::unix::net::UnixListener;
#[cfg(windows)]
use uds_windows::UnixListener;

use crate::control;
use crate::worker::TaskResult;
use crate::worker::{self, Worker};
use futures_util::StreamExt as _;
use handle::Handle;
use iroh::endpoint::{Connection, PathEvent, RecvStream, SendStream, presets};
use iroh::protocol::{AcceptError, Router};
use iroh::{Endpoint, RelayMode};
use localtime::LocalTime;
use protocol::service;
use protocol::service::Metrics;
use protocol::service::session;
use protocol::service::{ConnectionId, DisconnectError, DisconnectReason};
use radicle::cob::migrate;
use radicle::crypto::{Signer as _, SigningKey};
use radicle::node::address::Store as _;
use radicle::node::config::FetchPackSizeLimit;
use radicle::node::events::Emitter;
use radicle::node::notifications;
use radicle::node::policy::config as policy;
use radicle::node::{self, Address, Event, Link, NetworkPath, UserAgent};
use radicle::node::{NodeId, routing};
use radicle::profile::Home;
use radicle::{Storage, cob, git, storage};
use radicle_protocol::service::io::Io;
use radicle_protocol::worker::{FetchRequest, FetchResult};
use radicle_signals::Signal;
use thiserror::Error;
use tokio::io::AsyncReadExt;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio_util::io::SyncIoBridge;

/// Re-export MPSC from both Tokio and the Standard Library, so we can use them
/// in the same file without having to fully qualify them.
mod mpsc {
    pub(super) use std::sync::mpsc as std;
    pub(super) use tokio::sync::mpsc as tokio;
}

/// How long shutdown waits for network tasks to finish before aborting them.
// TODO: should this be configurable?
const NETWORK_TASK_SHUTDOWN_TIMEOUT: time::Duration = time::Duration::from_secs(3);

/// How long shutdown waits for iroh to drain and acknowledge connections.
const IROH_SHUTDOWN_TIMEOUT: time::Duration = time::Duration::from_secs(3);

/// How long the service waits for input when it has no pending wakeup.
const SERVICE_IDLE_TIMEOUT: time::Duration = time::Duration::from_secs(60 * 60);

const ALPN_GOSSIP: &[u8] = b"radicle/gossip/1";
const ALPN_GIT: &[u8] = b"radicle/git/1";

/// A command delivered to the synchronous service actor.
#[derive(Debug)]
pub enum ServiceInput {
    User(service::Command),
    Worker(TaskResult),
    Attempted(NodeId, Address),
    Connected(NodeId, ConnectionId, Address, Link),
    PathSelected(NodeId, ConnectionId, NetworkPath, Address),
    ConnectFailed(NodeId, protocol::service::ConnectError),
    Disconnected(NodeId, ConnectionId, DisconnectError),
    Message(NodeId, ConnectionId, service::Message),
    Listening(net::SocketAddr),
    FetchFailed {
        rid: radicle::identity::RepoId,
        remote: NodeId,
        error: String,
    },
    Shutdown,
}

/// Runtime initialization or execution error.
#[derive(Error, Debug)]
pub enum Error {
    #[error("routing database error: {0}")]
    Routing(#[from] routing::Error),
    #[error("cobs cache database error: {0}")]
    CobsCache(#[from] cob::cache::Error),
    #[error("node database error: {0}")]
    Database(#[from] node::db::Error),
    #[error("storage error: {0}")]
    Storage(#[from] storage::Error),
    #[error("policies database error: {0}")]
    Policy(#[from] policy::Error),
    #[error("notifications database error: {0}")]
    Notifications(#[from] notifications::Error),
    #[error("gossip database error: {0}")]
    Gossip(#[from] service::gossip::Error),
    #[error("address database error: {0}")]
    Address(#[from] node::address::Error),
    #[error("service error: {0}")]
    Service(Box<service::Error>),
    #[error("failed to send message to service")]
    ServiceSend(Box<ServiceInput>),
    #[error("service stopped unexpectedly")]
    ServiceStopped,
    #[error("control socket error: {0}")]
    Control(#[from] control::Error),
    #[error("iroh error: {0}")]
    Iroh(String),
    #[error("invalid {kind} URL '{url}' in the configuration: {reason}")]
    InvalidServerUrl {
        kind: &'static str,
        url: String,
        reason: String,
    },
    #[error("unsupported legacy transport configuration: {0}")]
    UnsupportedTransport(&'static str),
    #[error(
        "another node appears to be running; if this isn't the case, delete the socket file at '{0}' and restart the node"
    )]
    AlreadyRunning(PathBuf),
    #[error("failed to spawn thread: {0}")]
    Spawn(std::io::Error),
}

impl From<service::Error> for Error {
    fn from(e: service::Error) -> Self {
        Self::Service(Box::new(e))
    }
}

impl From<mpsc::std::SendError<ServiceInput>> for Error {
    fn from(input: mpsc::std::SendError<ServiceInput>) -> Self {
        Self::ServiceSend(Box::new(input.0))
    }
}

/// A control listener together with its ownership provenance.
pub enum ControlSocket {
    Bound(UnixListener, PathBuf),
    Received(UnixListener),
}

enum RuntimeOutput {
    Io(Io),
    Shutdown,
}

/// Node runtime. All database-owning state is moved to the service thread.
pub struct Runtime {
    control: ControlSocket,
    pub(crate) handle: Handle,
    signals: mpsc::std::Receiver<Signal>,
    config: node::Config,
    listen: Vec<net::SocketAddr>,
    secret_key: SigningKey,
    service: mpsc::std::Sender<ServiceInput>,
    output: mpsc::tokio::UnboundedReceiver<RuntimeOutput>,
    service_thread: std::thread::JoinHandle<()>,
    emitter: Emitter<Event>,

    notifications: notifications::StoreWriter,
    cache: cob::cache::StoreWriter,
    db: radicle::node::Database,
    worker_config: crate::worker::Config,
}

impl Runtime {
    /// Initialize databases, blocking actors, channels, workers and control socket.
    pub fn init(
        home: Home,
        config: node::Config,
        socket: PathBuf,
        listen: Vec<net::SocketAddr>,
        signals: mpsc::std::Receiver<Signal>,
        secret_key: SigningKey,
    ) -> Result<Runtime, Error> {
        if config.proxy.is_some() {
            return Err(Error::UnsupportedTransport("SOCKS5 proxy"));
        }
        #[cfg(feature = "tor")]
        if config.onion != node::config::AddressConfig::Drop {
            return Err(Error::UnsupportedTransport("Tor"));
        }
        #[cfg(feature = "i2p")]
        if config.i2p != node::config::AddressConfig::Drop {
            return Err(Error::UnsupportedTransport("I2P"));
        }

        let id = NodeId::from(*secret_key.public_key());
        let alias = config.alias.clone();
        let network = config.network;
        let rng = fastrand::Rng::new();
        let clock = LocalTime::now();
        let storage = Storage::open(home.storage(), git::UserInfo { alias, key: id })?;
        let seeding_policy = config.seeding_policy.into();

        for (key, _) in &config.extra {
            log::warn!(target: "node", "Unused or deprecated configuration attribute {key:?}");
        }

        let policies = policy::Config::new(seeding_policy, home.policies_mut()?);
        let notifications = home.notifications_mut()?;
        let mut cobs_cache = cob::cache::Store::open(home.cobs().join(cob::cache::COBS_DB_FILE))?;
        if let Err(cob::cache::Error::OutOfDate) = cobs_cache.check_version() {
            cobs_cache.migrate(&storage, migrate::log)?;
        } else {
            cobs_cache.check_version()?;
        }

        log::info!(target: "node", "Initializing service ({network:?})..");

        let announcement = service::gossip::node(&config, clock.into())
            .solve(Default::default())
            .expect("unable to solve node announcement proof of work");
        let db = home.database_mut(config.database)?.init(
            &id,
            announcement.features,
            &announcement.alias,
            &announcement.agent,
            announcement.timestamp,
            announcement.addresses.iter(),
        )?;
        let mut stores: service::Stores<_> = db.clone().into();
        if config.connect.is_empty() && stores.addresses().is_empty()? {
            for (alias, version, addrs) in network.bootstrap() {
                for addr in addrs {
                    let (nid, addr) = addr.into_pair();
                    stores.addresses_mut().insert(
                        &nid,
                        version,
                        node::Features::SEED,
                        &alias,
                        0,
                        &UserAgent::from_str("/radicle/runtime/bootstrap/")
                            .expect("valid user agent"),
                        clock.into(),
                        [node::KnownAddress::new(
                            addr,
                            node::address::Source::Bootstrap,
                        )],
                    )?;
                }
            }
        }

        let emitter: Emitter<Event> = Default::default();
        let mut service = service::Service::new(
            config.clone(),
            stores,
            storage.clone(),
            policies,
            secret_key.clone(),
            rng,
            announcement,
            emitter.clone(),
        );
        service.set_route_check(|addr, _| {
            addr.ip_to_socket_addr().is_none_or(crate::route::available)
        });
        service.initialize(clock)?;

        let (service_tx, input_rx) = mpsc::std::channel();

        let (output_tx, output) = mpsc::tokio::unbounded_channel();

        let service_thread = std::thread::Builder::new()
            .name(thread_name("service", &id))
            .spawn(move || run_service(service, input_rx, output_tx))
            .map_err(Error::Spawn)?;

        let handle = Handle::new(socket.clone(), service_tx.clone(), emitter.clone());
        let fetch = worker::FetchConfig {
            local: id,
            expiry: worker::garbage::Expiry::default(),
        };
        let control = Self::bind(socket)?;

        let capacity = config.workers.into();

        Ok(Self {
            control,
            handle,
            signals,
            config,
            listen,
            secret_key,
            service: service_tx,
            output,
            service_thread,
            emitter,
            notifications,
            cache: cobs_cache,
            db,
            worker_config: worker::Config::new(
                capacity,
                storage,
                fetch,
                seeding_policy,
                home.node().join(node::POLICIES_DB_FILE),
            ),
        })
    }

    /// Bind iroh and run both ALPN protocols until shutdown.
    pub async fn run(mut self) -> Result<(), Error> {
        let (listener, remove) = match self.control {
            ControlSocket::Bound(listener, path) => (listener, Some(path)),
            ControlSocket::Received(listener) => (listener, None),
        };

        let address_discovery = crate::iroh::address_discovery::AddressDiscovery::new(
            &self.db,
            self.config.network,
            &self.emitter,
        )
        .await?;

        // External addresses are only meaningful if the node listens.
        let external = if self.listen.is_empty() {
            if !self.config.external_addresses.is_empty() {
                log::debug!(target: "node", "External addresses are configured, but the node does not listen. Ignoring them.");
            }
            Vec::new()
        } else {
            external_addrs(&self.config.external_addresses).await
        };

        let mut builder = if self.config.network == node::config::Network::Test {
            Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled)
        } else {
            Endpoint::builder(crate::iroh::presets::Radicle::new(
                external.iter().copied(),
                self.config.mdns(),
                parse_server_urls("relay server", &self.config.relay_servers())?
                    .into_iter()
                    .map(iroh::RelayUrl::from)
                    .collect(),
                self.config.pkarr(),
                parse_server_urls("pkarr server", &self.config.pkarr_servers())?,
                self.config.dht(),
            ))
        };

        builder = builder.address_lookup(address_discovery.candidates().lookup());
        builder = builder.secret_key(iroh::SecretKey::from(self.secret_key.as_bytes()));
        if !self.listen.is_empty() {
            builder = builder.clear_ip_transports();
            for addr in &self.listen {
                builder = builder
                    .bind_addr(*addr)
                    .map_err(|e| Error::Iroh(e.to_string()))?;
            }
            for addr in external {
                builder = builder.external_addr(addr);
            }
        }

        let endpoint = builder
            .bind()
            .await
            .map_err(|e| Error::Iroh(e.to_string()))?;
        for addr in endpoint.bound_sockets() {
            self.service.send(ServiceInput::Listening(addr))?;
        }

        let (shutdown_tx, shutdown_rx) = watch::channel(false);
        let gossip = Arc::new(SharedForGossip {
            local: *self.secret_key.public_key(),
            endpoint: endpoint.clone(),
            candidates: address_discovery.candidates(),
            service: self.service.clone(),
            peers: tokio::sync::Mutex::new(HashMap::new()),
            outbound_tasks: tokio::sync::Mutex::new(HashMap::new()),
            shutdown: shutdown_rx,
        });

        let worker = Arc::new(SharedForWorker {
            service: self.service.clone(),
            jobs: AtomicU64::new(1),
            emitter: self.emitter.clone(),
            cache: self.cache.clone(),
            db: self.db.clone(),
            config: self.worker_config,
            notifications: self.notifications,
        });

        let router = Router::builder(endpoint.clone())
            .accept(
                ALPN_GOSSIP,
                GossipProtocolHandler {
                    shared: gossip.clone(),
                },
            )
            .accept(
                ALPN_GIT,
                GitProtocolHandler {
                    shared: worker.clone(),
                },
            )
            .spawn();

        let stopping = Arc::new(AtomicBool::new(false));
        listener
            .set_nonblocking(true)
            .map_err(|source| Error::Control(control::Error::Bind(source)))?;
        let control_thread = std::thread::Builder::new()
            .name(thread_name(
                "control-listener",
                &NodeId::from(*self.secret_key.public_key()),
            ))
            .spawn({
                let stop = stopping.clone();
                let handle = self.handle.clone();
                move || control::listen(listener, handle, stop)
            })
            .map_err(Error::Spawn)?;

        let mut poll = tokio::time::interval(time::Duration::from_millis(100));
        let mut tasks = JoinSet::new();
        let result = loop {
            tokio::select! {
                output = self.output.recv() => match output {
                    Some(RuntimeOutput::Io(io)) => dispatch(io, gossip.clone(), worker.clone(), endpoint.clone(), &mut tasks).await,
                    Some(RuntimeOutput::Shutdown) => break Ok(()),
                    // The service thread is gone without asking for shutdown.
                    None => break Err(Error::ServiceStopped),
                },
                Some(result) = tasks.join_next(), if !tasks.is_empty() => {
                    if let Err(err) = result && !err.is_cancelled() {
                        log::warn!(target: "node", "Network task failed: {err}");
                    }
                }
                _ = poll.tick() => {
                    address_discovery.update().await;
                    while let Ok(signal) = self.signals.try_recv() {
                        match signal {
                            Signal::Terminate | Signal::Interrupt => {
                                let _ = self.service.send(ServiceInput::Shutdown);
                            }
                            Signal::Hangup | Signal::WindowChanged => {}
                        }
                    }
                }
            }
        };

        stopping.store(true, Ordering::Release);
        let _ = shutdown_tx.send(true);
        if let Some(path) = &remove {
            // Wake a non-blocking control accept loop before joining it.
            let _ = std::os::unix::net::UnixStream::connect(path);
        }
        if tokio::time::timeout(NETWORK_TASK_SHUTDOWN_TIMEOUT, async {
            while tasks.join_next().await.is_some() {}
        })
        .await
        .is_err()
        {
            tasks.abort_all();
            while tasks.join_next().await.is_some() {}
        }
        let iroh_error = match tokio::time::timeout(IROH_SHUTDOWN_TIMEOUT, router.shutdown()).await
        {
            Ok(Ok(())) => None,
            Ok(Err(err)) => Some(Error::Iroh(err.to_string())),
            Err(_) => {
                log::warn!(target: "node", "Timed out waiting for iroh endpoint shutdown");
                None
            }
        };
        drop(gossip);
        let _ = control_thread.join();
        let _ = self.service_thread.join();
        if let Some(path) = remove {
            let _ = fs::remove_file(path);
        }
        match iroh_error {
            Some(error) => Err(error),
            None => result,
        }
    }

    #[cfg(all(feature = "socket2", feature = "systemd", target_os = "linux"))]
    fn receive_listener() -> Option<UnixListener> {
        let fd = unsafe { radicle_systemd::listen::fd("control") }.ok()??;
        let socket: socket2::Socket = unsafe { std::os::fd::FromRawFd::from_raw_fd(fd) };
        match socket.domain() {
            Ok(socket2::Domain::UNIX) => Some(UnixListener::from(socket)),
            _ => None,
        }
    }

    fn bind(path: PathBuf) -> Result<ControlSocket, Error> {
        #[cfg(all(feature = "socket2", feature = "systemd", target_os = "linux"))]
        if let Some(listener) = Self::receive_listener() {
            return Ok(ControlSocket::Received(listener));
        }

        log::info!(target: "node", "Binding control socket {}..", path.display());

        match UnixListener::bind(&path) {
            Ok(sock) => Ok(ControlSocket::Bound(sock, path)),
            Err(err) if err.kind() == io::ErrorKind::AddrInUse => Err(Error::AlreadyRunning(path)),
            Err(source) => Err(Error::Control(control::Error::Bind(source))),
        }
    }
}

/// Parse the URLs of servers from the configuration.
fn parse_server_urls(kind: &'static str, urls: &[String]) -> Result<Vec<url::Url>, Error> {
    urls.iter()
        .map(|url| {
            url.parse()
                .map_err(|err: url::ParseError| Error::InvalidServerUrl {
                    kind,
                    url: url.clone(),
                    reason: err.to_string(),
                })
        })
        .collect()
}

/// Name a thread after its purpose and the node it runs for, so that the logs
/// of several nodes in one process can be told apart.
pub(crate) fn thread_name(label: &str, nid: &NodeId) -> String {
    format!("{label}-{}", id_suffix(nid, 6))
}

/// The last `len` characters of an identifier. Unlike its first characters,
/// which are shared by all identifiers of a kind, they tell identifiers apart.
pub(crate) fn id_suffix(id: &impl std::fmt::Display, len: usize) -> String {
    let id = id.to_string();
    id[id.len().saturating_sub(len)..].to_owned()
}

fn run_service<D, S>(
    mut service: service::Service<D, S>,
    input: mpsc::std::Receiver<ServiceInput>,
    output: mpsc::tokio::UnboundedSender<RuntimeOutput>,
) where
    D: service::Store + Send + 'static,
    S: storage::WriteStorage + Send + 'static,
{
    let mut timers = Timers::default();
    loop {
        while let Some(io) = service.next() {
            if let Io::Wakeup(after) = io {
                timers.set(time::Instant::now(), after.into());
                continue;
            }
            if output.send(RuntimeOutput::Io(io)).is_err() {
                return;
            }
        }
        let received = input.recv_timeout(timers.timeout(time::Instant::now()));

        service.tick(LocalTime::now(), &Metrics::default());
        if timers.expire(time::Instant::now()) {
            service.wake();
        }

        match received {
            Ok(ServiceInput::User(cmd)) => service.command(cmd),
            Ok(ServiceInput::Worker(task)) => match task.result {
                FetchResult::Initiator { rid, result } => {
                    service.fetched(rid, task.remote, *result)
                }
                FetchResult::Responder { rid, result } => {
                    if let Some(rid) = rid {
                        log::debug!(target: "worker", "Git upload of {rid} to {} completed: {result:?}", task.remote);
                    }
                }
            },
            Ok(ServiceInput::Attempted(nid, addr)) => {
                service.attempted(nid, addr);
            }
            Ok(ServiceInput::Connected(nid, connection_id, addr, link)) => {
                service.connected(nid, connection_id, addr, link)
            }
            Ok(ServiceInput::PathSelected(nid, connection_id, path, via)) => {
                service.path_selected(nid, &connection_id, path, via)
            }
            Ok(ServiceInput::ConnectFailed(nid, err)) => service.connect_failed(nid, &err),
            Ok(ServiceInput::Disconnected(nid, connection_id, reason)) => {
                service.disconnected(nid, &connection_id, &reason)
            }
            Ok(ServiceInput::Message(nid, connection_id, message)) => {
                service.received_message(nid, &connection_id, message)
            }
            Ok(ServiceInput::Listening(addr)) => service.listening(addr),
            Ok(ServiceInput::FetchFailed { rid, remote, error }) => service.fetched(
                rid,
                remote,
                Err(radicle_protocol::worker::FetchError::Io(io::Error::other(
                    error,
                ))),
            ),
            Ok(ServiceInput::Shutdown) | Err(mpsc::std::RecvTimeoutError::Disconnected) => {
                let _ = output.send(RuntimeOutput::Shutdown);
                break;
            }
            Err(mpsc::std::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Deadlines requested by the service through [`Io::Wakeup`].
#[derive(Debug, Default)]
struct Timers(std::collections::BTreeSet<time::Instant>);

impl Timers {
    fn set(&mut self, now: time::Instant, after: time::Duration) {
        self.0.insert(now + after);
    }

    /// How long to wait for input before the earliest deadline passes.
    fn timeout(&self, now: time::Instant) -> time::Duration {
        self.0.first().map_or(SERVICE_IDLE_TIMEOUT, |deadline| {
            deadline.saturating_duration_since(now)
        })
    }

    /// Remove all deadlines that passed, returning whether there were any.
    fn expire(&mut self, now: time::Instant) -> bool {
        let pending = self.0.len();
        self.0.retain(|deadline| *deadline > now);
        self.0.len() < pending
    }
}

struct GossipPeer {
    id: ConnectionId,
    link: Link,
    connection: Connection,
    sender: mpsc::tokio::Sender<Vec<service::Message>>,
}

struct OutboundTask {
    task: tokio::task::AbortHandle,
    connection_id: Option<ConnectionId>,
}

struct SharedForWorker {
    notifications: notifications::StoreWriter,
    cache: cob::cache::StoreWriter,
    db: radicle::node::Database,
    config: crate::worker::Config,

    service: mpsc::std::Sender<ServiceInput>,
    jobs: AtomicU64,
    emitter: Emitter<Event>,
}

struct SharedForGossip {
    local: NodeId,
    endpoint: Endpoint,
    candidates: crate::iroh::address_discovery::Candidates,
    service: mpsc::std::Sender<ServiceInput>,
    peers: tokio::sync::Mutex<HashMap<NodeId, GossipPeer>>,
    /// Outbound dials and their gossip handlers, so disconnect can cancel a dial.
    outbound_tasks: tokio::sync::Mutex<HashMap<NodeId, OutboundTask>>,
    shutdown: watch::Receiver<bool>,
}

impl SharedForGossip {
    /// Report the network path selected for a connection to the service,
    /// with the address the peer is reached at over it.
    fn path_selected(
        &self,
        remote: NodeId,
        connection_id: &ConnectionId,
        addr: &iroh::TransportAddr,
    ) {
        let (path, via) = match addr {
            iroh::TransportAddr::Ip(addr) => (
                NetworkPath::Direct(*addr),
                self.candidates.address(&remote, addr),
            ),
            // The relay was found by looking up the node ID.
            iroh::TransportAddr::Relay(url) => (NetworkPath::Relay(url.to_string()), Address::Iroh),
            addr => {
                log::debug!(target: "gossip", "Ignoring unsupported network path {addr:?} to {remote}");
                return;
            }
        };
        let _ = self.service.send(ServiceInput::PathSelected(
            remote,
            connection_id.clone(),
            path,
            via,
        ));
    }

    async fn disconnect(
        &self,
        remote: NodeId,
        connection_id: Option<ConnectionId>,
        reason: DisconnectReason,
    ) {
        // Prevent a cancelled dial from installing a peer while we close it.
        let mut peers = self.peers.lock().await;
        let mut outbound = self.outbound_tasks.lock().await;
        let cancel = outbound
            .get(&remote)
            .is_some_and(|task| connection_id.is_none() || task.connection_id == connection_id);
        let mut target = connection_id;
        if cancel && let Some(task) = outbound.remove(&remote) {
            task.task.abort();
            target = target.or(task.connection_id);
        }
        if let Some(target) = target
            && peers.get(&remote).is_some_and(|peer| peer.id == target)
            && let Some(peer) = peers.remove(&remote)
        {
            // TODO: Use standard error code and reason.
            peer.connection
                .close(0u32.into(), reason.to_string().as_bytes());
        }
    }
}

/// Return the remote address of the network path a connection transmits on.
fn selected_path(connection: &Connection) -> Option<iroh::TransportAddr> {
    connection
        .paths()
        .iter()
        .find(|path| path.is_selected())
        .map(|path| path.remote_addr().clone())
}

/// Resolve the configured external addresses to socket addresses.
async fn external_addrs(addresses: &[Address]) -> Vec<net::SocketAddr> {
    let mut addrs = Vec::new();

    for address in addresses {
        match address {
            Address::Ipv4 { host, port } => {
                addrs.push(net::SocketAddr::V4(net::SocketAddrV4::new(*host, *port)));
            }
            Address::Ipv6 { host, port, .. } => {
                addrs.push(net::SocketAddr::V6(net::SocketAddrV6::new(
                    *host, *port, 0, 0,
                )));
            }
            Address::Dns { host, port } => {
                match tokio::net::lookup_host((host.as_str(), *port)).await {
                    Ok(resolved) => addrs.extend(resolved),
                    Err(err) => {
                        log::debug!(target: "node", "Unable to resolve external address {host}:{port}: {err}");
                    }
                }
            }
            #[cfg(feature = "tor")]
            address @ Address::Tor { .. } => {
                log::debug!(target: "node", "External address '{address}' ignored.");
            }
            #[cfg(feature = "i2p")]
            address @ Address::I2p { .. } => {
                log::debug!(target: "node", "External address '{address}' ignored.");
            }
            Address::Iroh => {
                // This is implicit, no need to set an external address.
            }
            address => {
                log::warn!(target: "node", "Unsupported external address '{address}' ignored.");
            }
        }
    }
    addrs
}

async fn dispatch(
    io: Io,
    gossip: Arc<SharedForGossip>,
    worker: Arc<SharedForWorker>,
    endpoint: Endpoint,
    tasks: &mut JoinSet<()>,
) {
    match io {
        Io::Write(remote, connection_id, messages) => {
            let peers = gossip.peers.lock().await;
            // Never wait for one peer here: that would stall all other I/O.
            if let Some(peer) = peers.get(&remote).filter(|p| p.id == connection_id)
                && let Err(mpsc::tokio::error::TrySendError::Full(_)) =
                    peer.sender.try_send(messages)
            {
                log::debug!(target: "gossip", "Gossip peer {remote} is not reading, disconnecting..");
                // TODO: Use standard error code and reason.
                peer.connection.close(0u32.into(), b"gossip peer too slow");
            }
        }
        Io::Connect(remote, addr) => {
            let shared = gossip.clone();
            // Register before the task can finish and try to remove itself.
            let mut outbound = gossip.outbound_tasks.lock().await;
            let task = tasks.spawn(async move {
                let _ = shared
                    .service
                    .send(ServiceInput::Attempted(remote, addr.clone()));
                let connection = async {
                    let id = iroh::PublicKey::from_bytes(std::borrow::Borrow::borrow(&remote))
                        .map_err(|err| service::ConnectError::Dial(Arc::new(err)))?;
                    shared.candidates.add(remote, &[addr]).await;
                    shared
                        .endpoint
                        .connect(id, ALPN_GOSSIP)
                        .await
                        .map_err(|err| match err {
                            iroh::endpoint::ConnectError::Connect {
                                source: iroh::endpoint::ConnectWithOptsError::SelfConnect { .. },
                                ..
                            } => service::ConnectError::SelfConnection,
                            err => service::ConnectError::Dial(Arc::new(err)),
                        })
                }
                .await;

                match connection {
                    Ok(connection) => {
                        GossipProtocolHandler {
                            shared: shared.clone(),
                        }
                        .run(connection, Link::Outbound)
                        .await
                    }
                    Err(err) => {
                        let _ = shared
                            .service
                            .send(ServiceInput::ConnectFailed(remote, err));
                    }
                }
                let mut outbound = shared.outbound_tasks.lock().await;
                if outbound
                    .get(&remote)
                    .is_some_and(|task| task.task.id() == tokio::task::id())
                {
                    outbound.remove(&remote);
                }
            });
            if let Some(previous) = outbound.insert(
                remote,
                OutboundTask {
                    task,
                    connection_id: None,
                },
            ) {
                previous.task.abort();
            }
        }
        Io::Disconnect(remote, connection_id, reason) => {
            gossip.disconnect(remote, connection_id, reason).await;
        }
        Io::Fetch {
            rid,
            remote,
            addresses,
            refs_at,
            reader_limit,
            config,
        } => {
            tasks.spawn(async move {
                gossip.candidates.add(remote, &addresses).await;
                if let Err(error) = run_outgoing_git(
                    worker.clone(),
                    rid,
                    remote,
                    refs_at,
                    reader_limit,
                    config,
                    endpoint,
                )
                .await
                {
                    let _ = gossip
                        .service
                        .send(ServiceInput::FetchFailed { rid, remote, error });
                }
            });
        }
        Io::Wakeup(_) => unreachable!("wakeups are scheduled on the service thread"),
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_outgoing_git(
    shared: Arc<SharedForWorker>,
    rid: radicle::identity::RepoId,
    remote: NodeId,
    refs_at: Option<Vec<radicle::storage::refs::RefsAt>>,
    reader_limit: node::config::FetchPackSizeLimit,
    config: radicle_protocol::fetcher::FetchConfig,
    endpoint: Endpoint,
) -> Result<(), String> {
    let id = match iroh::PublicKey::from_bytes(std::borrow::Borrow::borrow(&remote)) {
        Ok(id) => id,
        Err(err) => {
            return Err(format!("invalid remote node ID: {err}"));
        }
    };

    let connection = tokio::time::timeout(config.timeout(), endpoint.connect(id, ALPN_GIT))
        .await
        .map_err(|_| "Git dial timed out".to_owned())?
        .map_err(|e| e.to_string())?;

    let (send, recv) = connection.open_bi().await.map_err(|e| e.to_string())?;

    let fetch = FetchRequest::Initiator {
        rid,
        remote,
        refs_at,
        config: config.fetch_config(),
    };
    run_git_worker(shared, send, recv, fetch, config.timeout(), reader_limit).await
}

/// The sending half of a Git stream, which the fetch finishes as soon as it
/// has sent its last request.
struct GitSendStream(SyncIoBridge<SendStream>);

impl io::Write for GitSendStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        io::Write::write(&mut self.0, buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        io::Write::flush(&mut self.0)
    }
}

impl fetch::Finish for GitSendStream {
    fn finish(&mut self) -> io::Result<()> {
        self.0.shutdown()
    }
}

async fn run_git_worker(
    shared: Arc<SharedForWorker>,
    send: SendStream,
    recv: RecvStream,
    fetch: FetchRequest,
    timeout: time::Duration,
    reader_limit: FetchPackSizeLimit,
) -> Result<(), String> {
    let job = shared.jobs.fetch_add(1, Ordering::Relaxed);

    let limit = reader_limit.as_u64();

    let writer = GitSendStream(SyncIoBridge::new(send));
    let reader = SyncIoBridge::new(recv.take(limit));

    let remote = fetch.remote();

    let mut worker = Worker::new(
        shared.config.storage.clone(),
        shared.config.fetch.clone(),
        shared.notifications.clone(),
        shared.cache.clone(),
        shared.db.clone(),
        shared.config.policy,
        shared.config.policies_db.clone(),
        timeout,
    );

    let result = tokio::task::spawn_blocking(move || worker.process(fetch, job, reader, writer))
        .await
        .map_err(|e| e.to_string())?;

    let result = TaskResult {
        remote,
        result,
        job,
    };

    shared
        .service
        .send(ServiceInput::Worker(result))
        .map_err(|e| e.to_string())?;

    Ok(())
}

struct GossipProtocolHandler {
    shared: Arc<SharedForGossip>,
}

impl GossipProtocolHandler {
    async fn run(&self, connection: Connection, link: Link) {
        let remote = NodeId::from_bytes(*connection.remote_id());
        let connection_id = ConnectionId::new(connection.stable_id(), connection.clone());
        if link.is_outbound() {
            let mut outbound = self.shared.outbound_tasks.lock().await;
            if let Some(task) = outbound.get_mut(&remote)
                && task.task.id() == tokio::task::id()
            {
                task.connection_id = Some(connection_id.clone());
            }
        }

        // For gossip, we only allow one bidirectional stream per connection,
        // as multiple streams do not meaningfully map to the gossip protocol.
        connection.set_max_concurrent_bi_streams(1u8.into());

        // Gossip streams are always bidirectional, so we do not allow
        // any unidirectional stream.
        connection.set_max_concurrent_uni_streams(0u8.into());

        if remote == self.shared.local {
            // TODO: Use standard error code and reason.
            connection.close(0u32.into(), b"self connection");
            if link.is_outbound() {
                let _ = self.shared.service.send(ServiceInput::ConnectFailed(
                    remote,
                    service::ConnectError::SelfConnection,
                ));
            }
            return;
        }

        let preferred = if self.shared.local > remote {
            Link::Outbound
        } else {
            Link::Inbound
        };

        let streams = match link {
            Link::Outbound => connection.open_bi().await,
            Link::Inbound => connection.accept_bi().await,
        };

        let (mut send, mut recv) = match streams {
            Ok(streams) => streams,
            Err(err) => {
                log::debug!(target: "gossip", "Failed to open gossip stream with {remote}: {err}");
                if link.is_outbound() {
                    let _ = self.shared.service.send(ServiceInput::ConnectFailed(
                        remote,
                        service::ConnectError::Dial(Arc::new(err)),
                    ));
                }
                return;
            }
        };

        let (tx, mut rx) = mpsc::tokio::channel(32);
        {
            let mut peers = self.shared.peers.lock().await;
            if let Some(existing) = peers.get(&remote) {
                let new_wins = link == preferred && existing.link != preferred;
                if !new_wins {
                    // TODO: Use standard error code and reason.
                    connection.close(0u32.into(), b"duplicate gossip connection");
                    return;
                }
                existing
                    .connection
                    // TODO: Use standard error code and reason.
                    .close(0u32.into(), b"superseded gossip connection");
            }
            peers.insert(
                remote,
                GossipPeer {
                    id: connection_id.clone(),
                    link,
                    connection: connection.clone(),
                    sender: tx,
                },
            );
            // Report installations in the same order as updates to the peer registry.
            let _ = self.shared.service.send(ServiceInput::Connected(
                remote,
                connection_id.clone(),
                Address::Iroh,
                link,
            ));
        }
        let mut error = None;
        let mut shutdown = self.shared.shutdown.clone();

        let receive = async {
            loop {
                match crate::wire::read_message(&mut recv).await {
                    Ok((message, _bytes)) => {
                        match self.shared.service.send(ServiceInput::Message(
                            remote,
                            connection_id.clone(),
                            message,
                        )) {
                            Ok(_) => {}
                            Err(err) => {
                                log::warn!(target: "gossip", "Unable to send gossip message from {remote} to service: {err}");
                                return None;
                            }
                        }
                    }
                    Err(err) => return Some(err),
                }
            }
        };

        let transmit = async {
            while let Some(messages) = rx.recv().await {
                for message in messages {
                    crate::wire::write_message(&mut send, &message).await?;
                }
            }
            Ok::<_, crate::wire::Error>(())
        };

        // The path changes during the life of a connection, eg. from a relay
        // to a direct path, once one is established.
        let paths = async {
            // Subscribe before reading the selected path, so that no change
            // of it is missed.
            let mut events = connection.path_events();
            let mut selected = None;
            let mut report = |addr: Option<iroh::TransportAddr>| {
                if let Some(addr) = addr
                    && selected.as_ref() != Some(&addr)
                {
                    self.shared.path_selected(remote, &connection_id, &addr);
                    selected = Some(addr);
                }
            };
            report(selected_path(&connection));

            while let Some(event) = events.next().await {
                match event {
                    PathEvent::Selected { remote_addr, .. } => report(Some(remote_addr)),
                    // Events were missed, so read the selected path again.
                    PathEvent::Lagged { .. } => report(selected_path(&connection)),
                    _ => {}
                }
            }
            // The events end when the connection closes, which the other
            // branches below handle. This one never completes.
            std::future::pending::<Infallible>().await
        };

        tokio::pin!(receive);
        tokio::pin!(transmit);
        tokio::pin!(paths);

        tokio::select! {
            never = &mut paths => match never {},
            _ = shutdown.changed() => {
                // TODO: Use standard error code and reason.
                connection.close(0u32.into(), b"node shutting down");
            }
            result = &mut receive => {
                if let Some(err) = result {
                    match err {
                        crate::wire::Error::Oversized(_)
                        | crate::wire::Error::Decode(_)
                        | crate::wire::Error::Trailing(_) => {
                            log::debug!(target: "gossip", "Invalid gossip from {remote}: {err}");
                            error = Some(DisconnectError::Session(session::Error::Misbehavior));
                            // TODO: Use standard error code and reason.
                            connection.close(0u32.into(), b"invalid gossip");
                        }
                        err => error = Some(DisconnectError::Connection(Arc::new(err))),
                    }
                }
            }
            result = &mut transmit => {
                if let Err(err) = result {
                    log::warn!(target: "gossip", "Unable to send gossip to {remote}: {err}");
                    error = Some(DisconnectError::Connection(Arc::new(err)));
                    // TODO: Use standard error code and reason.
                    connection.close(0u32.into(), b"unable to encode gossip");
                }
            }
            _ = connection.closed() => {}
        }

        {
            let mut peers = self.shared.peers.lock().await;
            if peers
                .get(&remote)
                .is_some_and(|peer| peer.id == connection_id)
            {
                peers.remove(&remote);
            }
        }
        let error = error.unwrap_or_else(|| {
            DisconnectError::Connection(match connection.close_reason() {
                Some(err) => Arc::new(err),
                None => Arc::new(io::Error::from(io::ErrorKind::UnexpectedEof)),
            })
        });
        let _ = self.shared.service.send(ServiceInput::Disconnected(
            remote,
            connection_id.clone(),
            error,
        ));
    }
}

impl std::fmt::Debug for GossipProtocolHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GossipProtocolHandler").finish()
    }
}

impl iroh::protocol::ProtocolHandler for GossipProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        self.run(connection, Link::Inbound).await;
        Ok(())
    }
}

struct GitProtocolHandler {
    shared: Arc<SharedForWorker>,
}

impl GitProtocolHandler {
    async fn run(&self, connection: Connection) {
        let remote = NodeId::from_bytes(*connection.remote_id());
        let Ok((send, recv)) = connection.accept_bi().await else {
            return;
        };

        let fetch = FetchRequest::Responder {
            remote,
            emitter: self.shared.emitter.clone(),
        };
        if let Err(error) = run_git_worker(
            self.shared.clone(),
            send,
            recv,
            fetch,
            service::FETCH_TIMEOUT,
            FetchPackSizeLimit::default(),
        )
        .await
        {
            log::debug!(target: "worker", "Incoming Git connection from {remote} failed: {error}");
        }
    }
}

impl std::fmt::Debug for GitProtocolHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitProtocolHandler").finish()
    }
}

impl iroh::protocol::ProtocolHandler for GitProtocolHandler {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        self.run(connection).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn endpoint() -> Endpoint {
        Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .alpns(vec![ALPN_GOSSIP.to_vec()])
            .bind()
            .await
            .unwrap()
    }

    async fn connect(local: &Endpoint, remote: &Endpoint) -> (Connection, Connection) {
        let (local, remote) = tokio::join!(local.connect(remote.addr(), ALPN_GOSSIP), async {
            remote.accept().await.unwrap().await.unwrap()
        },);
        (local.unwrap(), remote)
    }

    fn gossip(
        endpoint: Endpoint,
    ) -> (
        Arc<SharedForGossip>,
        mpsc::std::Receiver<ServiceInput>,
        watch::Sender<bool>,
    ) {
        let (sender, receiver) = mpsc::std::channel();
        let (shutdown_sender, shutdown) = watch::channel(false);
        let shared = Arc::new(SharedForGossip {
            local: NodeId::from_bytes(*endpoint.id()),
            endpoint,
            candidates: Default::default(),
            service: sender,
            peers: Default::default(),
            outbound_tasks: Default::default(),
            shutdown,
        });
        (shared, receiver, shutdown_sender)
    }

    #[tokio::test]
    async fn invalid_gossip_reports_closed_connection() {
        let local = endpoint().await;
        let remote = endpoint().await;
        let (local_connection, remote_connection) = connect(&local, &remote).await;
        let remote_id = NodeId::from_bytes(*remote.id());
        let id = ConnectionId::new(local_connection.stable_id(), local_connection.clone());
        let (shared, receiver, _shutdown) = gossip(local.clone());
        let task = tokio::spawn(async move {
            GossipProtocolHandler { shared }
                .run(local_connection, Link::Inbound)
                .await;
        });

        let (mut send, _recv) = remote_connection.open_bi().await.unwrap();
        // A one-byte record with an invalid message type.
        send.write_all(&[1, 255]).await.unwrap();
        tokio::time::timeout(time::Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();

        // The network path may be reported at any time while connected.
        let mut inputs = receiver
            .try_iter()
            .filter(|input| !matches!(input, ServiceInput::PathSelected(..)));
        assert!(
            matches!(inputs.next(), Some(ServiceInput::Connected(nid, current, _, Link::Inbound)) if nid == remote_id && current == id)
        );
        assert!(
            matches!(inputs.next(), Some(ServiceInput::Disconnected(nid, current, DisconnectError::Session(session::Error::Misbehavior))) if nid == remote_id && current == id)
        );
        assert!(inputs.next().is_none());
        local.close().await;
        remote.close().await;
    }

    #[tokio::test]
    async fn delayed_disconnect_preserves_replacement_connection_and_task() {
        let local = endpoint().await;
        let remote = endpoint().await;
        let (old, old_remote) = connect(&local, &remote).await;
        let old_id = ConnectionId::new(old.stable_id(), old.clone());
        old.close(0u32.into(), b"replace connection");
        tokio::time::timeout(time::Duration::from_secs(5), old_remote.closed())
            .await
            .unwrap();
        let (current, _current_remote) = connect(&local, &remote).await;
        let current_id = ConnectionId::new(current.stable_id(), current.clone());
        assert_ne!(old_id, current_id);
        let remote_id = NodeId::from_bytes(*remote.id());
        let (shared, _receiver, _shutdown) = gossip(local.clone());
        let (sender, _messages) = mpsc::tokio::channel(1);
        shared.peers.lock().await.insert(
            remote_id,
            GossipPeer {
                id: current_id.clone(),
                link: Link::Outbound,
                connection: current.clone(),
                sender,
            },
        );
        let task = tokio::spawn(std::future::pending::<()>());
        shared.outbound_tasks.lock().await.insert(
            remote_id,
            OutboundTask {
                task: task.abort_handle(),
                connection_id: Some(current_id.clone()),
            },
        );

        shared
            .disconnect(
                remote_id,
                Some(old_id),
                DisconnectReason::Session(session::Error::Timeout),
            )
            .await;
        assert_eq!(
            shared.peers.lock().await.get(&remote_id).unwrap().id,
            current_id
        );
        assert!(current.close_reason().is_none());
        assert!(!task.is_finished());
        assert!(shared.outbound_tasks.lock().await.contains_key(&remote_id));

        shared
            .disconnect(remote_id, Some(current_id), DisconnectReason::Command)
            .await;
        assert!(shared.peers.lock().await.is_empty());
        assert!(shared.outbound_tasks.lock().await.is_empty());
        assert!(current.close_reason().is_some());
        assert!(task.await.unwrap_err().is_cancelled());
        local.close().await;
        remote.close().await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn git_send_stream_finish_ends_remote_read() {
        let local = endpoint().await;
        let remote = endpoint().await;
        let (local_connection, remote_connection) = connect(&local, &remote).await;
        let (send, _recv) = local_connection.open_bi().await.unwrap();

        let writer = tokio::task::spawn_blocking(move || {
            let mut writer = GitSendStream(SyncIoBridge::new(send));
            io::Write::write_all(&mut writer, b"0000").unwrap();
            fetch::Finish::finish(&mut writer).unwrap();
            writer
        });
        let (_send, mut recv) = remote_connection.accept_bi().await.unwrap();
        let received = tokio::time::timeout(time::Duration::from_secs(5), recv.read_to_end(64))
            .await
            .expect("finish must end the remote read while the writer is alive")
            .unwrap();
        assert_eq!(received, b"0000");

        drop(writer.await.unwrap());
        local.close().await;
        remote.close().await;
    }

    #[test]
    fn server_urls_are_parsed_or_rejected() {
        let parse = |urls: &[&str]| {
            let urls = urls.iter().map(|url| (*url).to_owned()).collect::<Vec<_>>();
            parse_server_urls("relay server", &urls)
        };

        assert_eq!(
            parse(&["https://relay.example/"]).unwrap(),
            vec![url::Url::parse("https://relay.example/").unwrap()]
        );
        assert_eq!(
            parse(&["https://relay.example/", "not a url"])
                .unwrap_err()
                .to_string(),
            "invalid relay server URL 'not a url' in the configuration: \
             relative URL without a base"
        );
    }

    #[test]
    fn thread_names_end_with_the_distinctive_part_of_the_nid() {
        let nid = NodeId::from_str("z6MkiswaKJ85vafhffCGBu2gdBsYoDAyHVBWRxL3j297fwS9").unwrap();
        assert_eq!(thread_name("service", &nid), "service-97fwS9");
    }

    #[test]
    fn timers_wait_for_the_earliest_deadline() {
        let now = time::Instant::now();
        let mut timers = Timers::default();
        assert_eq!(timers.timeout(now), SERVICE_IDLE_TIMEOUT);

        timers.set(now, time::Duration::from_secs(10));
        timers.set(now, time::Duration::from_secs(3));
        assert_eq!(timers.timeout(now), time::Duration::from_secs(3));
        assert_eq!(
            timers.timeout(now + time::Duration::from_secs(5)),
            time::Duration::ZERO
        );
    }

    #[test]
    fn timers_expire_only_passed_deadlines() {
        let now = time::Instant::now();
        let mut timers = Timers::default();
        timers.set(now, time::Duration::from_secs(3));
        timers.set(now, time::Duration::from_secs(10));

        assert!(!timers.expire(now + time::Duration::from_secs(2)));
        assert!(timers.expire(now + time::Duration::from_secs(3)));
        assert!(!timers.expire(now + time::Duration::from_secs(4)));
        assert_eq!(
            timers.timeout(now + time::Duration::from_secs(4)),
            time::Duration::from_secs(6)
        );
        assert!(timers.expire(now + time::Duration::from_secs(10)));
        assert_eq!(timers.timeout(now), SERVICE_IDLE_TIMEOUT);
    }
}
