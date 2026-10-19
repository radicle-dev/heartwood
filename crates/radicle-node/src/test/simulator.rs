//! A simple P2P network simulator. Acts as the _reactor_, but without doing any I/O.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};
use std::marker::PhantomData;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::{env, fmt, io};

use localtime::{LocalDuration, LocalTime};
use log::*;
use protocol::service::ServiceState as _;
use protocol::service::io::Io;
use protocol::service::{ConnectError, ConnectionId, DisconnectError, Message, Metrics};
use protocol::worker::FetchError;
use protocol::worker::fetch::FetchResult;
use radicle::identity::RepoId;
use radicle::node::Address;
use radicle::node::Link;
use radicle::node::NodeId;
use radicle::node::events::Event;
use radicle::storage::Namespaces;
use radicle::storage::{ReadRepository, WriteStorage};
use radicle::test::arbitrary;

use super::peer::Peer;

/// Minimum latency between peers.
pub const MIN_LATENCY: LocalDuration = LocalDuration::from_millis(1);

/// Simulated service input.
#[derive(Debug, Clone)]
pub enum Input {
    /// Connection attempt underway.
    Connecting {
        /// Remote peer id.
        id: NodeId,
        /// Address used to connect.
        addr: Address,
    },
    /// New connection with a peer.
    Connected {
        /// Remote peer id.
        id: NodeId,
        /// Opaque transport connection identity.
        connection_id: ConnectionId,
        /// Remote peer address.
        addr: Address,
        /// Link direction.
        link: Link,
    },
    /// An outbound connection attempt failed.
    ConnectFailed(NodeId, Rc<ConnectError>),
    /// Disconnected from peer.
    Disconnected(NodeId, ConnectionId, Rc<DisconnectError>),
    /// Received messages from a remote peer.
    Received(NodeId, ConnectionId, Vec<Message>),
    /// Fetch completed for a node.
    Fetched(RepoId, NodeId, Rc<Result<FetchResult, FetchError>>),
    /// Used to advance the state machine after some wall time has passed.
    Wake,
}

/// A scheduled service input.
#[derive(Debug, Clone)]
pub struct Scheduled {
    /// The node for which this input is scheduled.
    pub node: NodeId,
    /// The remote peer from which this input originates.
    /// If the input originates from the local node, this should be set to the zero address.
    pub remote: NodeId,
    /// The input being scheduled.
    pub input: Input,
}

impl fmt::Display for Scheduled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.input {
            Input::Received(from, _, msgs) => {
                write!(f, "{} <- {} ({:?})", self.node, from, msgs)
            }
            Input::Connected {
                id: addr,
                link: Link::Inbound,
                ..
            } => write!(f, "{} <== {}: Connected", self.node, addr),
            Input::Connected {
                id: addr,
                link: Link::Outbound,
                ..
            } => write!(f, "{} ==> {}: Connected", self.node, addr),
            Input::Connecting { id, .. } => {
                write!(f, "{} => {}: Connecting", self.node, id)
            }
            Input::Disconnected(addr, _, reason) => {
                write!(f, "{} =/= {}: Disconnected: {}", self.node, addr, reason)
            }
            Input::ConnectFailed(id, reason) => {
                write!(f, "{} =/=> {}: Connect failed: {}", self.node, id, reason)
            }
            Input::Wake => {
                write!(f, "{}: Tock", self.node)
            }
            Input::Fetched(rid, nid, _) => {
                write!(f, "{} <<~ {} ({}): Fetched", self.node, nid, rid)
            }
        }
    }
}

/// Inbox of scheduled state machine inputs to be delivered to the simulated nodes.
#[derive(Debug)]
pub struct Inbox {
    /// The set of scheduled inputs. We use a `BTreeMap` to ensure inputs are always
    /// ordered by scheduled delivery time.
    messages: BTreeMap<LocalTime, Scheduled>,
}

impl Inbox {
    /// Add a scheduled input to the inbox.
    fn insert(&mut self, mut time: LocalTime, msg: Scheduled) {
        // Make sure we don't overwrite an existing message by using the same time slot.
        while self.messages.contains_key(&time) {
            time = time + MIN_LATENCY;
        }
        self.messages.insert(time, msg);
    }

    /// Check whether a node is already due to wake at the given time. Since inputs that
    /// collide are moved to later time slots, check those slots too.
    fn is_waking(&self, node: &NodeId, mut time: LocalTime) -> bool {
        while let Some(scheduled) = self.messages.get(&time) {
            if scheduled.node == *node && matches!(scheduled.input, Input::Wake) {
                return true;
            }
            time = time + MIN_LATENCY;
        }
        false
    }

    /// Get the next scheduled input to be delivered.
    fn next(&mut self) -> Option<(LocalTime, Scheduled)> {
        self.messages
            .iter()
            .next()
            .map(|(time, scheduled)| (*time, scheduled.clone()))
    }

    /// Get the last message sent between two peers. Only checks one direction.
    fn last(&self, node: &NodeId, remote: &NodeId) -> Option<(&LocalTime, &Scheduled)> {
        self.messages
            .iter()
            .rev()
            .find(|(_, v)| &v.node == node && &v.remote == remote)
    }
}

/// Simulation options.
#[derive(Debug, Clone)]
pub struct Options {
    /// Minimum and maximum latency between nodes, in seconds.
    pub latency: Range<u64>,
    /// Probability that network I/O fails.
    /// A rate of `1.0` means 100% of I/O fails.
    pub failure_rate: f64,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            latency: Range::default(),
            failure_rate: 0.,
        }
    }
}

/// A peer-to-peer node simulation.
pub struct Simulation<S> {
    /// Inbox of inputs to be delivered by the simulation.
    inbox: Inbox,
    /// Events emitted during simulation.
    events: BTreeMap<NodeId, VecDeque<Event>>,
    /// Messages received during simulation.
    messages: Vec<(NodeId, NodeId, Message)>,
    /// Simulated latencies between nodes.
    latencies: BTreeMap<(NodeId, NodeId), LocalDuration>,
    /// Network partitions between two nodes.
    partitions: BTreeSet<(NodeId, NodeId)>,
    /// Set of existing connections between nodes.
    connections: BTreeMap<(NodeId, NodeId), ConnectionId>,
    /// Set of connection attempts.
    attempts: BTreeSet<(NodeId, NodeId)>,
    /// Simulation options.
    opts: Options,
    /// Start time of simulation.
    start_time: LocalTime,
    /// Current simulation time. Updated when a scheduled message is processed.
    time: LocalTime,
    /// RNG.
    rng: RefCell<fastrand::Rng>,
    /// Storage type.
    storage: PhantomData<S>,
}

impl<S> Simulation<S>
where
    S: WriteStorage + 'static,
{
    /// Environment variable that sets the seed of new simulations.
    const SEED_VAR: &str = "RAD_SIM_SEED";

    /// Create a new simulation, seeded from [`Self::SEED_VAR`] if it is set,
    /// and randomly otherwise.
    pub fn new(time: LocalTime, opts: Options) -> Self {
        let seed = env::var(Self::SEED_VAR)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or_else(|| fastrand::u64(..));

        // Log the seed so that we can reproduce the simulation if needed.
        log::info!(
            target: "sim",
            "Simulation seed is {seed}, set {}={seed} to reproduce.",
            Self::SEED_VAR
        );

        Self::with_seed(time, seed, opts)
    }

    /// Create a new simulation with the given seed.
    pub fn with_seed(time: LocalTime, seed: u64, opts: Options) -> Self {
        Self {
            inbox: Inbox {
                messages: BTreeMap::new(),
            },
            events: BTreeMap::new(),
            messages: Vec::new(),
            partitions: BTreeSet::new(),
            latencies: BTreeMap::new(),
            connections: BTreeMap::new(),
            attempts: BTreeSet::new(),
            opts,
            start_time: time,
            time,
            rng: RefCell::new(fastrand::Rng::with_seed(seed)),
            storage: PhantomData,
        }
    }

    /// Check whether the simulation is done, ie. there are no more messages to process.
    pub fn is_done(&self) -> bool {
        self.inbox.messages.is_empty()
    }

    /// Total amount of simulated time elapsed.
    pub fn elapsed(&self) -> LocalDuration {
        self.time - self.start_time
    }

    /// Check whether the simulation has settled, ie. the only messages left to process
    /// are (periodic) timeouts.
    pub fn is_settled(&self) -> bool {
        self.inbox
            .messages
            .iter()
            .all(|(_, s)| matches!(s.input, Input::Wake))
    }

    /// Get all messages received by nodes during the simulation.
    pub fn messages(&mut self) -> &[(NodeId, NodeId, Message)] {
        &self.messages
    }

    /// Get the simulation's random number generator, seeded with its seed.
    pub fn rng(&self) -> RefMut<'_, fastrand::Rng> {
        self.rng.borrow_mut()
    }

    /// Get the latency between two nodes. The minimum latency between nodes is 1 millisecond.
    pub fn latency(&self, from: NodeId, to: NodeId) -> LocalDuration {
        self.latencies
            .get(&(from, to))
            .cloned()
            .map(|l| if l < MIN_LATENCY { MIN_LATENCY } else { l })
            .unwrap_or_else(|| MIN_LATENCY)
    }

    /// Run the simulation while the given predicate holds.
    pub fn run_while<'a>(
        &mut self,
        peers: impl IntoIterator<Item = &'a mut Peer<S>>,
        pred: impl Fn(&Self) -> bool,
    ) {
        let mut nodes: BTreeMap<_, _> = peers.into_iter().map(|p| (*p.nid(), p)).collect();

        self.messages.clear();
        self.events.clear();
        self.start_time = self.time;

        while self.step_(&mut nodes) {
            if !pred(self) {
                break;
            }
        }
    }

    fn step_(&mut self, nodes: &mut BTreeMap<NodeId, &mut Peer<S>>) -> bool {
        if !self.opts.latency.is_empty() {
            // Configure latencies.
            for (i, from) in nodes.keys().enumerate() {
                for to in nodes.keys().skip(i + 1) {
                    let range = self.opts.latency.clone();
                    let latency = LocalDuration::from_millis(
                        self.rng
                            .borrow_mut()
                            .u128(range.start as u128 * 1_000..range.end as u128 * 1_000),
                    );

                    self.latencies.entry((*from, *to)).or_insert(latency);
                    self.latencies.entry((*to, *from)).or_insert(latency);
                }
            }
        }

        // Create and heal partitions.
        // TODO: These aren't really "network" partitions, as they are only
        // between individual nodes. We need to think about more realistic
        // scenarios. We should also think about creating various network
        // topologies.
        if self.elapsed().as_secs().is_multiple_of(10) {
            for (i, x) in nodes.keys().enumerate() {
                for y in nodes.keys().skip(i + 1) {
                    if self.is_fallible() {
                        self.partitions.insert((*x, *y));
                    } else {
                        self.partitions.remove(&(*x, *y));
                    }
                }
            }
        }

        // Schedule any messages in the pipes.
        for peer in nodes.values_mut() {
            let id = *peer.nid();

            while let Some(o) = peer.next() {
                self.schedule(&id, *peer.clock(), o);
            }
        }
        if let Some((time, next)) = self.inbox.next() {
            let elapsed = (time - self.start_time).as_millis();
            if matches!(next.input, Input::Wake) {
                trace!(target: "sim", "{elapsed:05} {next}");
            } else {
                // TODO: This can be confusing, since this event may not actually be passed to
                // the service. It would be best to only log the events that are being sent
                // to the service, or to log when an input is being dropped.
                info!(target: "sim", "{:05} {} ({})", elapsed, next, self.inbox.messages.len());
            }
            assert!(time >= self.time, "Time only moves forwards!");

            self.time = time;
            self.inbox.messages.remove(&time);

            let Scheduled { input, node, .. } = next;

            if let Some(ref mut p) = nodes.get_mut(&node) {
                p.tick(time, &Metrics::default());

                match input {
                    Input::Connecting { id, addr } => {
                        if self.attempts.insert((node, id)) {
                            // TODO: Also call `inbound` for inbound attempts.
                            p.attempted(id, addr);
                        }
                    }
                    Input::Connected {
                        id,
                        connection_id,
                        addr,
                        link,
                    } => {
                        let conn = (node, id);

                        let attempted = link.is_outbound() && self.attempts.remove(&conn);
                        if (attempted || link.is_inbound()) && !self.connections.contains_key(&conn)
                        {
                            self.connections.insert(conn, connection_id.clone());
                            p.connected(id, connection_id, addr, link);
                        }
                    }
                    Input::ConnectFailed(id, reason) => {
                        if self.attempts.remove(&(node, id)) {
                            p.connect_failed(id, &reason);
                        }
                    }
                    Input::Disconnected(id, connection_id, reason) => {
                        let conn = (node, id);
                        if self.connections.get(&conn) == Some(&connection_id) {
                            self.connections.remove(&conn);
                        }
                        p.disconnected(id, &connection_id, &reason);
                    }
                    Input::Wake => p.wake(),
                    Input::Received(from, connection_id, msgs) => {
                        for msg in msgs.clone() {
                            p.received_message(from, &connection_id, msg);
                        }
                        self.messages
                            .extend(msgs.into_iter().map(|m| (from, *p.nid(), m)));
                    }
                    Input::Fetched(rid, nid, result) => {
                        let mut result = Rc::try_unwrap(result).unwrap();
                        let repo = match p.storage().repository_mut(rid) {
                            Ok(repo) => repo,
                            Err(e) if e.is_not_found() => p.storage().create(rid).unwrap(),
                            Err(e) => panic!("Failed to open repository: {e}"),
                        };

                        match &mut result {
                            Ok(FetchResult {
                                namespaces,
                                updated,
                                doc,
                                ..
                            }) => {
                                *updated =
                                    radicle::test::fetch(&repo, &nid, Namespaces::All).unwrap();
                                *namespaces = updated
                                    .iter()
                                    .map(|r| {
                                        NodeId::from_namespaced(&r.name().to_namespaced().unwrap())
                                            .unwrap()
                                    })
                                    .collect();
                                *doc = repo.identity_doc().unwrap();
                            }
                            Err(err) => panic!("Error fetching: {err}"),
                        }
                        p.fetched(rid, nid, result);
                    }
                }
                while let Some(o) = p.next() {
                    self.schedule(&node, *p.clock(), o);
                }
            } else {
                panic!("Node {node} not found when attempting to schedule {input:?}",);
            }
        }
        !self.is_done()
    }

    /// Process a service output event from a node with the given clock.
    pub fn schedule(&mut self, node: &NodeId, clock: LocalTime, out: Io) {
        let g = &mut qcheck::Gen::default();
        let node = *node;

        match out {
            Io::Write(receiver, connection_id, msgs) => {
                if msgs.is_empty() {
                    return;
                }
                // If the other end has disconnected the sender with some latency, there may not be
                // a connection remaining to use.
                if self.connections.get(&(node, receiver)) != Some(&connection_id) {
                    return;
                }
                let receiving_id = self
                    .connections
                    .get(&(receiver, node))
                    .cloned()
                    .unwrap_or(connection_id);
                let sender = node;

                if self.is_partitioned(sender, receiver) {
                    // Drop message if nodes are partitioned.
                    info!(
                        target: "sim",
                        "{sender} -> {receiver} (DROPPED)",
                    );
                    return;
                }

                // Schedule message in the future, ensuring messages don't arrive out-of-order
                // between two peers.
                let latency = self.latency(node, receiver);
                let time = self
                    .inbox
                    .last(&receiver, &sender)
                    .map(|(k, _)| *k)
                    .unwrap_or_else(|| self.time);
                let time = time + latency;
                let elapsed = (time - self.start_time).as_millis();

                for msg in &msgs {
                    info!(
                        target: "sim",
                        "{elapsed:05} {sender} -> {receiver} ({msg:?}) (+{latency})"
                    );
                }

                self.inbox.insert(
                    time,
                    Scheduled {
                        remote: sender,
                        node: receiver,
                        input: Input::Received(sender, receiving_id, msgs),
                    },
                );
            }
            Io::Connect(remote, addr) => {
                assert!(remote != node, "self-connections are not allowed");
                let connection_id = super::peer::connection_id();

                self.inbox.insert(
                    self.time + MIN_LATENCY,
                    Scheduled {
                        node,
                        remote,
                        input: Input::Connecting {
                            id: remote,
                            addr: addr.clone(),
                        },
                    },
                );

                // Fail to connect if the nodes are partitioned.
                if self.is_partitioned(node, remote) {
                    log::info!(target: "sim", "{node} -/-> {remote} (partitioned)");

                    // Sometimes, the service gets a failure input, other times it just hangs.
                    if self.rng.borrow_mut().bool() {
                        self.inbox.insert(
                            self.time + MIN_LATENCY,
                            Scheduled {
                                node,
                                remote,
                                input: Input::ConnectFailed(
                                    remote,
                                    Rc::new(ConnectError::Dial(Arc::new(io::Error::from(
                                        io::ErrorKind::UnexpectedEof,
                                    )))),
                                ),
                            },
                        );
                    }
                    return;
                }

                let latency = MIN_LATENCY + self.latency(node, remote);

                self.inbox.insert(
                    // The remote will get the connection attempt with some latency.
                    self.time + latency,
                    Scheduled {
                        node: remote,
                        remote: node,
                        input: Input::Connected {
                            id: node,
                            connection_id: connection_id.clone(),
                            addr: Address::from(std::net::SocketAddr::from(([0, 0, 0, 0], 0))),
                            link: Link::Inbound,
                        },
                    },
                );
                self.inbox.insert(
                    // The local node will have established the connection after some latency.
                    self.time + latency,
                    Scheduled {
                        remote,
                        node,
                        input: Input::Connected {
                            id: remote,
                            connection_id,
                            addr,
                            link: Link::Outbound,
                        },
                    },
                );
            }
            Io::Disconnect(remote, connection_id, _) => {
                if connection_id.is_none() {
                    self.attempts.remove(&(node, remote));
                    return;
                }
                // Nb. It's possible for disconnects to happen simultaneously from both ends, hence
                // it can be that a node will try to disconnect a remote that is already
                // disconnected from the other side.
                //
                // It's also possible that the connection was only attempted and never succeeded,
                // in which case we would return here.
                if self.connections.get(&(node, remote)) != connection_id.as_ref() {
                    debug!(target: "sim", "Ignoring disconnect of {remote} from {node}");
                    return;
                };
                self.connections.remove(&(node, remote));
                let Some(receiving_id) = self.connections.get(&(remote, node)).cloned() else {
                    return;
                };
                let latency = self.latency(node, remote);

                // The remote node receives the disconnection with some delay.
                self.inbox.insert(
                    self.time + latency,
                    Scheduled {
                        node: remote,
                        remote: node,
                        input: Input::Disconnected(
                            node,
                            receiving_id,
                            Rc::new(DisconnectError::Connection(Arc::new(io::Error::from(
                                io::ErrorKind::ConnectionReset,
                            )))),
                        ),
                    },
                );
            }
            Io::Wakeup(duration) => {
                // NOTE: A node's clock may be ahead of the simulation,
                // e.g., after `Peer::elapse`.
                let time = clock.max(self.time) + duration;

                if !self.inbox.is_waking(&node, time) {
                    self.inbox.insert(
                        time,
                        Scheduled {
                            node,
                            // The remote is not applicable for this type of output.
                            remote: [0; 32].into(),
                            input: Input::Wake,
                        },
                    );
                }
            }
            Io::Fetch { rid, remote, .. } => {
                log::info!(
                    target: "sim",
                    "{:05} {} ~> {} ({}): Fetch outgoing",
                    self.elapsed().as_millis(), node, remote, rid
                );

                if self.is_fallible() {
                    self.inbox.insert(
                        self.time + LocalDuration::from_secs(3),
                        Scheduled {
                            node,
                            remote,
                            input: Input::Fetched(
                                rid,
                                remote,
                                Rc::new(Err(FetchError::Io(io::ErrorKind::Other.into()))),
                            ),
                        },
                    );
                } else {
                    self.inbox.insert(
                        self.time + LocalDuration::from_secs(3),
                        Scheduled {
                            node,
                            remote,
                            input: Input::Fetched(
                                rid,
                                remote,
                                Rc::new(Ok(FetchResult {
                                    updated: vec![],
                                    canonical:
                                        protocol::worker::fetch::UpdatedCanonicalRefs::default(),
                                    namespaces: HashSet::new(),
                                    clone: true,
                                    doc: arbitrary::doc_at(g, rid.object_format()),
                                })),
                            ),
                        },
                    );
                }
            }
        }
    }

    /// Check whether we should fail the next operation.
    fn is_fallible(&self) -> bool {
        self.rng.borrow_mut().f64() % 1.0 < self.opts.failure_rate
    }

    /// Check whether two nodes are partitioned.
    fn is_partitioned(&self, a: NodeId, b: NodeId) -> bool {
        self.partitions.contains(&(a, b)) || self.partitions.contains(&(b, a))
    }
}

#[cfg(test)]
mod tests {
    use radicle::crypto::{Signer as _, SigningKey};
    use radicle::test::storage::MockStorage;

    use crate::test::peer::{AMY, BOB, CID};

    use super::*;

    /// Node ID of a test peer.
    fn nid(id: u8) -> NodeId {
        *SigningKey::mock(id.into()).public_key()
    }

    /// Nodes scheduled to wake, in order of their wake time.
    fn wakes(sim: &Simulation<MockStorage>) -> Vec<(LocalTime, NodeId)> {
        sim.inbox
            .messages
            .iter()
            .filter(|(_, s)| matches!(s.input, Input::Wake))
            .map(|(t, s)| (*t, s.node))
            .collect()
    }

    #[test]
    fn wake_every_node() {
        let time = LocalTime::from_secs(1_700_000_000);
        let mut sim = Simulation::<MockStorage>::with_seed(time, 1, Options::default());
        let (amy, bob) = (nid(AMY), nid(BOB));
        let duration = LocalDuration::from_secs(6);

        sim.schedule(&amy, time, Io::Wakeup(duration));
        sim.schedule(&amy, time, Io::Wakeup(duration));
        sim.schedule(&bob, time, Io::Wakeup(duration));
        sim.schedule(&bob, time, Io::Wakeup(duration));

        let nodes = wakes(&sim).into_iter().map(|(_, n)| n).collect::<Vec<_>>();
        assert_eq!(nodes, [amy, bob]);
    }

    #[test]
    fn wake_node_on_its_clock() {
        let time = LocalTime::from_secs(1_700_000_000);
        let mut sim = Simulation::<MockStorage>::with_seed(time, 1, Options::default());
        let (amy, bob, cid) = (nid(AMY), nid(BOB), nid(CID));
        let (two, six) = (LocalDuration::from_secs(2), LocalDuration::from_secs(6));

        sim.schedule(&amy, time + two, Io::Wakeup(six));
        sim.schedule(&bob, time, Io::Wakeup(six));
        // A clock behind the simulation must not schedule a wakeup in the past.
        sim.schedule(&cid, time - six, Io::Wakeup(two));

        assert_eq!(
            wakes(&sim),
            [
                (time + two, cid),
                (time + six, bob),
                (time + six + two, amy)
            ]
        );
    }
}
