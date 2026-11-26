use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::mpsc;
use std::{fmt, time};

use radicle::node::{FetchResult, Severity};
use radicle::node::{Link, NetworkPath, Timestamp};
pub use radicle::node::{PingState, State};
use radicle::storage::refs::RefsAt;

use crate::service::message;
use crate::service::message::Message;
use crate::service::{Address, LocalDuration, LocalTime, NodeId, Outbox, RepoId, Rng};

/// Time after which a connection is considered stable.
pub const CONNECTION_STABLE_THRESHOLD: LocalDuration = LocalDuration::from_mins(1);
/// Maximum items in the fetch queue.
pub const MAX_FETCH_QUEUE_SIZE: usize = 128;

/// Opaque identity of an established transport connection.
///
/// The transport supplies a value unique among live connection allocations and
/// an owner that reserves it until queued notifications and I/O have been handled.
#[derive(Clone)]
pub struct ConnectionId {
    value: usize,
    _owner: Arc<dyn Send + Sync>,
}

impl ConnectionId {
    /// Wrap a transport's connection identity and retain its allocation owner.
    /// The owner must prevent reuse of `value` until it is dropped.
    pub fn new(value: usize, owner: impl Send + Sync + 'static) -> Self {
        Self {
            value,
            _owner: Arc::new(owner),
        }
    }
}

impl fmt::Debug for ConnectionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ConnectionId").field(&self.value).finish()
    }
}

impl PartialEq for ConnectionId {
    fn eq(&self, other: &Self) -> bool {
        self.value == other.value
    }
}

impl Eq for ConnectionId {}

#[derive(thiserror::Error, Debug, Clone, Copy)]
pub enum Error {
    /// The remote peer sent an invalid announcement timestamp,
    /// for eg. a timestamp far in the future.
    #[error("invalid announcement timestamp: {0}")]
    InvalidTimestamp(InvalidTimestamp),
    /// The remote peer sent git protocol messages while we were expecting
    /// gossip messages. Or vice-versa.
    #[error("protocol mismatch")]
    ProtocolMismatch,
    /// The remote peer did something that violates the protocol rules.
    #[error("peer misbehaved")]
    Misbehavior,
    /// The remote peer timed out.
    #[error("peer timed out")]
    Timeout,
}

impl Error {
    pub(crate) fn future_timestamp(theirs: Timestamp, ours: Timestamp) -> Self {
        Self::InvalidTimestamp(InvalidTimestamp::Future { theirs, ours })
    }
}

#[derive(thiserror::Error, Debug, Clone, Copy)]
pub enum InvalidTimestamp {
    #[error("{theirs} appears too far in the future compared to {ours}")]
    Future { theirs: Timestamp, ours: Timestamp },
}

impl Error {
    /// Return the severity for this error.
    #[must_use]
    pub fn severity(&self) -> Severity {
        match self {
            Self::InvalidTimestamp(_) => Severity::High,
            Self::ProtocolMismatch => Severity::High,
            Self::Misbehavior => Severity::High,
            Self::Timeout => Severity::Low,
        }
    }
}

/// Error when trying to queue a fetch.
#[derive(thiserror::Error, Debug, Clone)]
pub enum QueueError {
    /// The item already exists in the queue.
    #[error("item is already queued")]
    Duplicate(QueuedFetch),
    /// The queue is at capacity.
    #[error("queue capacity reached")]
    CapacityReached(QueuedFetch),
}

impl QueueError {
    /// Get the inner [`QueuedFetch`].
    #[must_use]
    pub fn inner(&self) -> &QueuedFetch {
        match self {
            Self::Duplicate(f) => f,
            Self::CapacityReached(f) => f,
        }
    }
}

/// Fetch waiting to be processed, in the fetch queue.
#[derive(Debug, Clone)]
pub struct QueuedFetch {
    /// Repo being fetched.
    pub rid: RepoId,
    /// Peer being fetched from.
    pub from: NodeId,
    /// Refs being fetched.
    pub refs_at: Vec<RefsAt>,
    /// The timeout given for the fetch request.
    pub timeout: time::Duration,
    /// Result channel.
    pub channel: Option<mpsc::Sender<FetchResult>>,
}

impl PartialEq for QueuedFetch {
    fn eq(&self, other: &Self) -> bool {
        self.rid == other.rid
            && self.from == other.from
            && self.refs_at == other.refs_at
            && self.channel.is_none()
            && other.channel.is_none()
    }
}

/// A partially delivered subscription response.
#[derive(Debug, Clone)]
pub(super) struct Replay {
    pub request: message::Subscribe,
    pub cursor: super::gossip::store::Cursor,
    pub resume: LocalTime,
    pub pong: Option<message::ZeroBytes>,
    pub replacement: Option<message::Subscribe>,
}

impl Replay {
    pub fn new(request: message::Subscribe, now: LocalTime) -> Self {
        Self {
            cursor: super::gossip::store::Cursor::new(request.since),
            request,
            resume: now,
            pong: None,
            replacement: None,
        }
    }
}

/// A peer session. Each connected peer will have one session.
#[derive(Debug, Clone)]
pub struct Session {
    /// Peer id.
    pub id: NodeId,
    /// Peer address.
    pub addr: Address,
    /// Network path the connection transmits on, once known, and the address
    /// the peer is reached at over it. The peer may be reached by another
    /// route than [`Session::addr`].
    pub path: Option<(NetworkPath, Address)>,
    /// Connection direction.
    pub link: Link,
    /// Established connection, if the session has completed connecting.
    pub connection_id: Option<ConnectionId>,
    /// Whether we should attempt to re-connect
    /// to this peer upon disconnection.
    pub persistent: bool,
    /// Peer connection state.
    pub state: State,
    /// Peer subscription.
    pub subscribe: Option<message::Subscribe>,
    pub(super) replay: Option<Box<Replay>>,
    /// Last time a message was received from the peer.
    pub last_active: LocalTime,
    /// Earliest timestamp of any announcement dropped by the rate limiter.
    pub(super) earliest_dropped: Option<Timestamp>,

    /// Connection attempts. For persistent peers, Tracks
    /// how many times we've attempted to connect. We reset this to zero
    /// upon successful connection, once the connection is stable.
    attempts: usize,
    /// Source of entropy.
    rng: Rng,
}

impl fmt::Display for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut attrs = Vec::new();
        let state = self.state.to_string();
        let link = self.link.to_string();

        attrs.push(link.as_str());

        if self.persistent {
            attrs.push("persistent");
        }

        attrs.push(state.as_str());

        write!(f, "{} [{}]", self.id, attrs.join(" "))
    }
}

impl From<&Session> for radicle::node::Session {
    fn from(s: &Session) -> Self {
        Self {
            nid: s.id,
            link: s.link,
            addr: s.addr.clone(),
            path: s.path.as_ref().map(|(path, _)| path.clone()),
            state: s.state.clone(),
        }
    }
}

impl Session {
    #[must_use]
    pub fn outbound(id: NodeId, addr: Address, persistent: bool, rng: Rng) -> Self {
        Self {
            id,
            addr,
            path: None,
            state: State::Initial,
            link: Link::Outbound,
            connection_id: None,
            subscribe: None,
            replay: None,
            persistent,
            earliest_dropped: None,
            last_active: LocalTime::default(),
            attempts: 1,
            rng,
        }
    }

    #[must_use]
    pub fn inbound(
        id: NodeId,
        connection_id: ConnectionId,
        addr: Address,
        persistent: bool,
        rng: Rng,
        time: LocalTime,
    ) -> Self {
        Self {
            id,
            addr,
            path: None,
            state: State::Connected {
                since: time,
                ping: PingState::default(),
                latencies: VecDeque::default(),
                stable: false,
            },
            link: Link::Inbound,
            connection_id: Some(connection_id),
            subscribe: None,
            replay: None,
            persistent,
            earliest_dropped: None,
            last_active: time,
            attempts: 0,
            rng,
        }
    }

    #[must_use]
    pub fn is_connecting(&self) -> bool {
        matches!(self.state, State::Attempted)
    }

    #[must_use]
    pub fn is_stable(&self) -> bool {
        matches!(self.state, State::Connected { stable: true, .. })
    }

    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.state.is_connected()
    }

    #[must_use]
    pub fn is_disconnected(&self) -> bool {
        matches!(self.state, State::Disconnected { .. })
    }

    #[must_use]
    pub fn is_initial(&self) -> bool {
        matches!(self.state, State::Initial)
    }

    #[must_use]
    pub fn attempts(&self) -> usize {
        self.attempts
    }

    /// Run 'idle' task for session.
    pub fn idle(&mut self, now: LocalTime) {
        if let State::Connected {
            since,
            ref mut stable,
            ..
        } = self.state
            && now >= since
            && now.duration_since(since) >= CONNECTION_STABLE_THRESHOLD
        {
            *stable = true;
            // Reset number of attempts for stable connections.
            self.attempts = 0;
        }
    }

    /// Move the session state to "attempted". Returns `false` if the session was not in the
    /// "initial" state, in which case the session is left untouched.
    #[must_use]
    pub fn to_attempted(&mut self) -> bool {
        if !self.is_initial() {
            return false;
        }
        self.state = State::Attempted;
        self.attempts += 1;

        true
    }

    /// The address the peer is reached at, falling back to the address that
    /// was dialed while the network path is not known.
    pub fn address(&self) -> &Address {
        self.path.as_ref().map_or(&self.addr, |(_, via)| via)
    }

    /// Record the network path in use, and the address it reaches the peer at.
    pub fn to_path(&mut self, path: NetworkPath, via: Address) {
        self.path = Some((path, via));
    }

    pub fn to_connected(&mut self, connection_id: ConnectionId, since: LocalTime) {
        self.connection_id = Some(connection_id);
        self.last_active = since;
        self.earliest_dropped = None;
        self.replay = None;
        self.subscribe = None;
        self.path = None;

        if let State::Connected { .. } = &self.state {
            log::debug!(target: "service", "Session {} is already in 'connected' state, resetting..", self.id);
        };
        self.state = State::Connected {
            since,
            ping: PingState::default(),
            latencies: VecDeque::default(),
            stable: false,
        };
    }

    /// Move the session state to "disconnected". Returns any pending RID
    /// that was requested.
    pub fn to_disconnected(&mut self, since: LocalTime, retry_at: LocalTime) {
        self.replay = None;
        self.connection_id = None;
        self.path = None;
        self.state = State::Disconnected { since, retry_at };
    }

    /// Return to initial state from disconnected state. This state transition
    /// happens when we attempt to re-connect to a disconnected peer.
    pub fn to_initial(&mut self) {
        assert!(
            self.is_disconnected(),
            "Can only transition to 'initial' state from 'disconnected' state"
        );
        self.state = State::Initial;
    }

    pub fn ping(&mut self, since: LocalTime, reactor: &mut Outbox) -> Result<(), Error> {
        if let State::Connected { ping, .. } = &mut self.state {
            let msg = message::Ping::new(&mut self.rng);
            *ping = PingState::AwaitingResponse {
                len: msg.ponglen,
                since,
            };
            reactor.write(self, Message::Ping(msg));
        }
        Ok(())
    }
}
