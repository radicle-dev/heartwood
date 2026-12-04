mod features;

pub mod address;

pub mod command;
pub mod config;
pub mod db;
pub mod events;
pub mod notifications;
pub mod policy;
pub mod refs;
pub mod routing;
pub mod seed;
pub mod sync;
pub mod timestamp;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fmt::Display;
use std::io::{BufRead, BufReader};
use std::marker::PhantomData;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::{ControlFlow, Deref};
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::{fmt, io, net, thread, time};

#[cfg(unix)]
use std::os::unix::net::UnixStream;
#[cfg(windows)]
use uds_windows::UnixStream;

use localtime::{LocalDuration, LocalTime};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json as json;

use crate::crypto::PublicKey;
use crate::git;
use crate::identity::RepoId;
use crate::node::config::ConnectAddress;
use crate::profile;
use crate::storage::RefUpdate;
use crate::storage::refs::{FeatureLevel, RefsAt};

pub use address::KnownAddress;
pub use command::{Command, CommandResult, ConnectOptions, DEFAULT_TIMEOUT, Success};
pub use config::Config;
pub use db::Database;
pub use events::{Event, Events};
pub use features::Features;
pub use radicle_core::NodeId;
pub use seed::SyncedAt;
pub use timestamp::Timestamp;

/// Peer-to-peer protocol version.
// TODO: discuss whether this should be bumped.
pub const PROTOCOL_VERSION: u8 = 1;
/// Default Radicle protocol port.
pub const DEFAULT_PORT: u16 = 8776;
/// Default timeout when waiting for an event to be received on the
/// [`Handle::subscribe`] channel.
pub const DEFAULT_SUBSCRIBE_TIMEOUT: time::Duration = time::Duration::from_secs(5);
/// Maximum length in bytes of a node alias.
pub const MAX_ALIAS_LENGTH: usize = 32;
/// Penalty threshold at which point we avoid connecting to this node.
pub const PENALTY_CONNECT_THRESHOLD: u8 = 32;
/// Penalty threshold at which point we ban this node.
pub const PENALTY_BAN_THRESHOLD: u8 = 64;
/// Filename of node database under the node directory.
pub const NODE_DB_FILE: &str = "node.db";
/// Filename of policies database under the node directory.
pub const POLICIES_DB_FILE: &str = "policies.db";
/// Filename of notifications database under the node directory.
pub const NOTIFICATIONS_DB_FILE: &str = "notifications.db";

#[derive(Debug, Copy, Clone, Default, PartialEq, Eq)]
pub enum PingState {
    #[default]
    /// The peer has not been sent a ping.
    None,
    /// A ping has been sent and is waiting on the peer's response.
    AwaitingResponse {
        /// Length of pong payload expected.
        len: u16,
        /// Since when are we waiting.
        since: LocalTime,
    },
    /// The peer was successfully pinged.
    Ok,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[allow(clippy::large_enum_variant)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum State {
    /// Initial state for outgoing connections.
    Initial,
    /// Connection attempted successfully.
    Attempted,
    /// Initial state after handshake protocol hand-off.
    #[serde(rename_all = "camelCase")]
    Connected {
        /// Connected since this time.
        since: LocalTime,
        /// Ping state.
        #[serde(skip)]
        ping: PingState,
        /// Measured latencies for this peer.
        #[serde(skip)]
        latencies: VecDeque<LocalDuration>,
        /// Whether the connection is stable.
        #[serde(skip)]
        stable: bool,
    },
    /// When a peer is disconnected.
    #[serde(rename_all = "camelCase")]
    Disconnected {
        /// Since when has this peer been disconnected.
        since: LocalTime,
        /// When to retry the connection.
        retry_at: LocalTime,
    },
}

impl State {
    /// Check if this is a connected state.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected { .. })
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Initial => {
                write!(f, "initial")
            }
            Self::Attempted { .. } => {
                write!(f, "attempted")
            }
            Self::Connected { .. } => {
                write!(f, "connected")
            }
            Self::Disconnected { .. } => {
                write!(f, "disconnected")
            }
        }
    }
}

/// Severity of a peer misbehavior or a connection problem.
#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Severity {
    Low = 0,
    Medium = 1,
    High = 8,
}

/// Node connection penalty. Nodes with a high penalty are deprioritized as peers.
#[derive(Debug, Copy, Clone, PartialEq, Eq, Default, PartialOrd, Ord)]
pub struct Penalty(u8);

impl Penalty {
    /// If the penalty threshold is reached, at which point we should just avoid
    /// connecting to this node.
    #[must_use]
    pub fn is_connect_threshold_reached(&self) -> bool {
        self.0 >= PENALTY_CONNECT_THRESHOLD
    }

    #[must_use]
    pub fn is_ban_threshold_reached(&self) -> bool {
        self.0 >= PENALTY_BAN_THRESHOLD
    }
}

/// Repository sync status for our own refs.
#[derive(Debug, PartialEq, Eq, Clone, Serialize, Deserialize)]
#[serde(tag = "status")]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum SyncStatus {
    /// We're in sync.
    #[serde(rename_all = "camelCase")]
    Synced {
        /// At what ref was the remote synced at.
        at: SyncedAt,
    },
    /// We're out of sync.
    #[serde(rename_all = "camelCase")]
    OutOfSync {
        /// Local head of our `rad/sigrefs`.
        local: SyncedAt,
        /// Remote head of our `rad/sigrefs`.
        remote: SyncedAt,
    },
}

impl Ord for SyncStatus {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Synced { at: left }, Self::Synced { at: right }) => left.cmp(right),
            (Self::Synced { at }, Self::OutOfSync { remote, .. }) => at.cmp(remote),
            (Self::OutOfSync { remote, .. }, Self::Synced { at }) => remote.cmp(at),
            (Self::OutOfSync { remote: left, .. }, Self::OutOfSync { remote: right, .. }) => {
                left.cmp(right)
            }
        }
    }
}

impl PartialOrd for SyncStatus {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Node user agent.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
#[cfg_attr(
    feature = "schemars",
    schemars(description = "\
    A user agent string that starts and ends with the symbol '/', and contains segments of the form 'client:version' separated by '/'. \
    The client and version parts must be non-empty, and must consist of printable ASCII characters excluding '/' and ':'. \
    The entire string must be at most 64 characters long.",
    extend(
        "examples" = [
            "/radicle:1.9.0/",
            "/example:42.0.0/other-client:2.3.4/",
        ],
        "pattern" = r"^/([^:/\s]+((:[^:/\s]+))?/)+$",
    ),
))]
pub struct UserAgent(
    #[cfg_attr(feature = "schemars", schemars(
        length(min = 3, max = UserAgent::LEN_MAX),
    ))]
    String,
);

impl UserAgent {
    const LEN_MAX: usize = 64;

    /// Return a reference to the user agent string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Return a user agent that can be used for testing purposes.
    #[cfg(any(test, feature = "test"))]
    #[must_use]
    pub fn test() -> Self {
        UserAgent("/radicle:test/".to_owned())
    }
}

impl Default for UserAgent {
    fn default() -> Self {
        const NAME: &str = env!("CARGO_PKG_NAME");
        const VERSION: &str = env!("RADICLE_VERSION");

        // The length check can be performed at compile time.
        #[allow(clippy::int_plus_one)]
        const _: () = assert!(1 + NAME.len() + 1 + VERSION.len() + 1 <= UserAgent::LEN_MAX);

        // All other checks are performed by the `FromStr` implementation
        // at run time.
        UserAgent::from_str(&format!("/{NAME}:{VERSION}/"))
            .expect("default user agent should be valid")
    }
}

impl std::fmt::Display for UserAgent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for UserAgent {
    type Err = String;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let reserved = ['/', ':'];

        if input.len() > UserAgent::LEN_MAX {
            return Err(input.to_owned());
        }
        let Some(s) = input.strip_prefix('/') else {
            return Err(input.to_owned());
        };
        let Some(s) = s.strip_suffix('/') else {
            return Err(input.to_owned());
        };
        if s.is_empty() {
            return Err(input.to_owned());
        }
        if s.split('/').all(|segment| {
            if let Some((client, version)) = segment.split_once(':') {
                if client.is_empty() || version.is_empty() {
                    false
                } else {
                    let client = client
                        .chars()
                        .all(|c| c.is_ascii_graphic() && !reserved.contains(&c));
                    let version = version
                        .chars()
                        .all(|c| c.is_ascii_graphic() || !reserved.contains(&c));
                    client && version
                }
            } else {
                true
            }
        }) {
            Ok(Self(input.to_owned()))
        } else {
            Err(input.to_owned())
        }
    }
}

impl AsRef<str> for UserAgent {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

/// Node alias, i.e. a short and memorable name for it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Clone, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Alias(
    // To exclude control characters, one might be inclined to use the character
    // class `[[:cntrl:]]` which is understood by the `regex` crate.
    // However, the patterns in JSON schema must conform to ECMA-262, which does
    // not specify the character class.
    // Thus, we unfold its definition from <https://www.unicode.org/reports/tr18/#cntrl>,
    // which refers to the "general category" named "Cc",
    // see <https://unicode.org/reports/tr44/#General_Category_Values>.
    // We obtain the two ranges below from <https://www.unicode.org/notes/tn36/Categories.txt>.
    #[cfg_attr(
        feature = "schemars",
        schemars(regex(pattern = r"^[^\x00-\x1F\x7F-\x9F\s]{0,32}$"), length(max = 32))
    )]
    String,
);

impl Alias {
    /// Create a new alias from a string. Panics if the string is not a valid alias.
    pub fn new(alias: impl ToString) -> Self {
        let alias = alias.to_string();

        match Self::from_str(&alias) {
            Ok(a) => a,
            Err(e) => panic!("Alias::new: {e}"),
        }
    }

    /// Return a reference to the alias string.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl From<Alias> for String {
    fn from(value: Alias) -> Self {
        value.0
    }
}

impl From<&NodeId> for Alias {
    fn from(nid: &NodeId) -> Self {
        Alias(nid.to_string())
    }
}

impl fmt::Display for Alias {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

impl Deref for Alias {
    type Target = str;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<str> for Alias {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl From<&Alias> for [u8; 32] {
    fn from(input: &Alias) -> [u8; 32] {
        let mut alias = [0u8; 32];

        alias
            .split_at_mut(input.len())
            .0
            .copy_from_slice(input.as_bytes());
        alias
    }
}

#[derive(thiserror::Error, Debug)]
pub enum AliasError {
    #[error("alias cannot be empty")]
    Empty,
    #[error("alias cannot be greater than {MAX_ALIAS_LENGTH} bytes")]
    MaxBytesExceeded,
    #[error("alias cannot contain whitespace or control characters")]
    InvalidCharacter,
}

impl FromStr for Alias {
    type Err = AliasError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.is_empty() {
            return Err(AliasError::Empty);
        }
        if s.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Err(AliasError::InvalidCharacter);
        }
        if s.len() > MAX_ALIAS_LENGTH {
            return Err(AliasError::MaxBytesExceeded);
        }
        Ok(Self(s.to_owned()))
    }
}

impl TryFrom<String> for Alias {
    type Error = AliasError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Alias::from_str(&value)
    }
}

impl TryFrom<&sqlite::Value> for Alias {
    type Error = sqlite::Error;

    fn try_from(value: &sqlite::Value) -> Result<Self, Self::Error> {
        match value {
            sqlite::Value::String(s) => Self::from_str(s).map_err(|e| sqlite::Error {
                code: None,
                message: Some(e.to_string()),
            }),
            sqlite::Value::Binary(_)
            | sqlite::Value::Float(_)
            | sqlite::Value::Integer(_)
            | sqlite::Value::Null => Err(sqlite::Error {
                code: None,
                message: Some(format!(
                    "sql: invalid type {:?} for alias, expected {:?}",
                    value.kind(),
                    sqlite::Type::String
                )),
            }),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Host {
    Ip(IpAddr),

    Dns(String),

    #[cfg(feature = "tor")]
    Tor(tor_hscrypto::pk::HsId),

    #[cfg(feature = "i2p")]
    I2p(String),

    Iroh,
}

impl std::fmt::Display for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Host::Ip(ip) => ip.fmt(f),
            Host::Dns(dns) => dns.fmt(f),
            #[cfg(feature = "tor")]
            Host::Tor(onion) => safelog::DisplayRedacted::display_unredacted(onion).fmt(f),
            #[cfg(feature = "i2p")]
            Host::I2p(i2p) => i2p.fmt(f),
            Host::Iroh => "iroh".fmt(f),
        }
    }
}

#[derive(thiserror::Error, Debug)]
#[cfg(feature = "tor")]
pub enum HostParseError {
    #[error(transparent)]
    Tor(#[from] tor_hscrypto::pk::HsIdParseError),
}

#[cfg(not(feature = "tor"))]
type HostParseError = std::convert::Infallible;

impl std::str::FromStr for Host {
    type Err = HostParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("iroh") {
            return Ok(Host::Iroh);
        }

        // NOTE: For I2P addresses we do not do any further validation.
        #[cfg(any(feature = "tor", feature = "i2p"))]
        match s.rsplit_once(".") {
            #[cfg(feature = "tor")]
            Some((_, tld)) if tld.eq_ignore_ascii_case("onion") => {
                return Ok(Host::Tor(tor_hscrypto::pk::HsId::from_str(s)?));
            }
            #[cfg(feature = "i2p")]
            Some((_, tld)) if tld.eq_ignore_ascii_case("i2p") => {
                return Ok(Host::I2p(s.to_owned()));
            }
            #[cfg(feature = "i2p")]
            Some((prefix, tld))
                if tld.eq_ignore_ascii_case("alt")
                    && prefix
                        .rsplit_once(".")
                        .is_some_and(|(_, tld)| tld.eq_ignore_ascii_case("i2p")) =>
            {
                return Ok(Host::I2p(s.to_owned()));
            }
            _ => {}
        }

        if let Ok(ip) = IpAddr::from_str(s) {
            return Ok(Host::Ip(ip));
        }

        Ok(Host::Dns(s.to_owned()))
    }
}

impl From<IpAddr> for Host {
    fn from(ip: IpAddr) -> Self {
        Host::Ip(ip)
    }
}

/// Peer public protocol address.
#[derive(Clone, Eq, PartialEq, Debug, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
#[cfg_attr(
    feature = "schemars",
    derive(schemars::JsonSchema),
    schemars(description = "\
    An IP address, or a DNS name, or a Tor onion name, or an I2P address,\
    followed by the symbol ':', followed by a UDP port number, or the string 'iroh'.",
    extend("examples" = [
            "xmrhfasfg5suueegrnc4gsgyi2tyclcy5oz7f5drnrodmdtob6t2ioyd.onion:8776",
            "f2atcc7udeub5kh4nkljtjwyk7ikjviorufzgwnfwhkphljl3vhq.b32.i2p:8776",
            "seed.example.com:8776",
            "192.0.2.0:31337",
            "iroh",
        ],
        "pattern" = "^((.+:((6553[0-5])|(655[0-2][0-9])|(65[0-4][0-9]{2})|(6[0-4][0-9]{3})|([1-5][0-9]{4})|([0-5]{0,5})|([0-9]{1,4})))|iroh)$",
    ),
))]
#[repr(u8)]
#[non_exhaustive]
pub enum Address {
    Ipv4 {
        host: Ipv4Addr,
        port: u16,
    } = Self::IPV4,
    Ipv6 {
        host: Ipv6Addr,
        port: u16,

        /// See documentation of [`Address::is_ipv6_without_square_brackets`] for details.
        #[deprecated]
        without_square_brackets: bool,
    } = Self::IPV6,
    Dns {
        host: String,
        port: u16,
    } = Self::DNS,
    #[cfg(feature = "tor")]
    Tor {
        host: tor_hscrypto::pk::HsId,
        port: u16,
    } = Self::TOR,
    #[cfg(feature = "i2p")]
    I2p {
        host: String,
        port: u16,
    } = Self::I2P,
    Iroh = Self::IROH,
}

impl Address {
    pub const IPV4: u8 = 1;
    pub const IPV6: u8 = 2;
    pub const DNS: u8 = 3;
    pub const TOR: u8 = 4;
    pub const I2P: u8 = 5;
    pub const IROH: u8 = 6;

    pub fn ip(ip: IpAddr, port: u16) -> Self {
        match ip {
            IpAddr::V4(ip) => Address::Ipv4 { host: ip, port },
            IpAddr::V6(ip) => Address::Ipv6 {
                host: ip,
                port,
                without_square_brackets: false,
            },
        }
    }

    /// Check whether this address is from the local network.
    #[must_use]
    pub fn is_local(&self) -> bool {
        match self {
            Self::Ipv4 { host, .. } => address::ipv4_is_local(host),
            Self::Ipv6 { host, .. } => address::ipv6_is_local(host),
            Self::Dns { host, .. } => {
                let name = host.strip_suffix(".").unwrap_or(host);

                // RFC 2606, Section 2
                // <https://datatracker.ietf.org/doc/html/rfc2606#section-2>
                name.ends_with(".localhost") || name == "localhost"
            }
            _ => false,
        }
    }

    /// Check whether this address is globally routable.
    #[must_use]
    pub fn is_routable(&self) -> bool {
        match self {
            Self::Ipv4 { host, .. } => address::ipv4_is_routable(host),
            Self::Ipv6 { host, .. } => address::ipv6_is_routable(host),
            Self::Dns { .. } => !self.is_local(),
            _ => true,
        }
    }

    /// Return the [`Host`] of the [`Address`].
    #[must_use]
    pub fn host(&self) -> Host {
        match self {
            Self::Ipv4 { host, .. } => Host::Ip(IpAddr::V4(*host)),
            Self::Ipv6 { host, .. } => Host::Ip(IpAddr::V6(*host)),
            Self::Dns { host, .. } => Host::Dns(host.clone()),
            #[cfg(feature = "tor")]
            Self::Tor { host, .. } => Host::Tor(*host),
            #[cfg(feature = "i2p")]
            Self::I2p { host, .. } => Host::I2p(host.clone()),
            Self::Iroh => Host::Iroh,
        }
    }

    /// Returns `true` if the [`Host`] is a Tor onion address.
    #[cfg(feature = "tor")]
    #[must_use]
    pub fn is_onion(&self) -> bool {
        matches!(self, Self::Tor { .. })
    }

    /// Returns `true` if the [`Host`] is an I2P address.
    #[cfg(feature = "i2p")]
    #[must_use]
    pub fn is_i2p(&self) -> bool {
        matches!(self, Self::I2p { .. })
    }

    /// Return the port number of the [`Address`].
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        match self {
            Self::Ipv4 { port, .. } => Some(*port),
            Self::Ipv6 { port, .. } => Some(*port),
            Self::Dns { port, .. } => Some(*port),
            #[cfg(feature = "tor")]
            Self::Tor { port, .. } => Some(*port),
            #[cfg(feature = "i2p")]
            Self::I2p { port, .. } => Some(*port),
            Self::Iroh => None,
        }
    }

    #[must_use]
    pub fn display_compact(&self) -> impl Display + use<> {
        let host = match self.host() {
            Host::Ip(IpAddr::V4(ip)) => ip.to_string(),
            Host::Ip(IpAddr::V6(ip)) => format!("[{ip}]"),
            Host::Dns(dns) => dns.clone(),
            #[cfg(feature = "tor")]
            Host::Tor(onion) => {
                let onion = safelog::DisplayRedacted::display_unredacted(&onion).to_string();
                let start = onion.chars().take(8).collect::<String>();
                let end = onion
                    .chars()
                    .skip(onion.len() - 8 - ".onion".len())
                    .collect::<String>();
                format!("{start}…{end}")
            }
            #[cfg(feature = "i2p")]
            Host::I2p(i2p) => i2p.to_string(),
            Host::Iroh => Host::Iroh.to_string(),
        };

        match self.port() {
            Some(port) => format!("{host}:{port}"),
            None => host,
        }
    }

    /// If this address corresponds directly to a socket address
    /// (only the variants [`Self::Ipv4`] and [`Self::Ipv6`] do),
    /// produce a corresponding [`std::net::SocketAddr`].
    ///
    /// Do not confuse this with [`std::net::ToSocketAddrs`],
    /// which will additionally attempt resolution of [`Self::Dns`].
    ///
    /// Note that this will copy the IP address and the port. To prevent copies,
    /// use `match` and consume the `host` and `port` fields
    /// (which are present on both variants [`Self::Ipv4`] and [`Self::Ipv6`])
    /// directly.
    pub fn ip_to_socket_addr(&self) -> Option<net::SocketAddr> {
        match self {
            Self::Ipv4 { host, port } => Some(net::SocketAddr::new(IpAddr::V4(*host), *port)),
            Self::Ipv6 { host, port, .. } => Some(net::SocketAddr::new(IpAddr::V6(*host), *port)),
            _ => None,
        }
    }

    /// If this address corresponds directly to an IP address
    /// (only the variants [`Self::Ipv4`] and [`Self::Ipv6`] do),
    /// produce a corresponding [`std::net::IpAddr`].
    ///
    /// Note that this will copy the IP address. To prevent a copy, use `match`
    /// and consume the `host` field (which is present on both variants
    /// [`Self::Ipv4`] and [`Self::Ipv6`]) directly.
    pub fn ip_addr(&self) -> Option<IpAddr> {
        match self {
            Self::Ipv4 { host, .. } => Some(IpAddr::V4(*host)),
            Self::Ipv6 { host, .. } => Some(IpAddr::V6(*host)),
            _ => None,
        }
    }

    pub fn discriminant_u8(&self) -> u8 {
        match self {
            Self::Ipv4 { .. } => Self::IPV4,
            Self::Ipv6 { .. } => Self::IPV6,
            Self::Dns { .. } => Self::DNS,
            #[cfg(feature = "tor")]
            Self::Tor { .. } => Self::TOR,
            #[cfg(feature = "i2p")]
            Self::I2p { .. } => Self::I2P,
            Self::Iroh => Self::IROH,
        }
    }

    pub fn discriminant_str(&self) -> &'static str {
        match self {
            Self::Ipv4 { .. } => "ipv4",
            Self::Ipv6 { .. } => "ipv6",
            Self::Dns { .. } => "dns",
            #[cfg(feature = "tor")]
            Self::Tor { .. } => "onion",
            #[cfg(feature = "i2p")]
            Self::I2p { .. } => "i2p",
            Self::Iroh => "iroh",
        }
    }

    /// Returns `true` if the address was parsed from a string that
    /// mentioned an IPv6 address without square brackets.
    /// May be used to warn the user, since this format is deprecated.
    /// This function itself is deprecated and will be removed without further
    /// notice when the format is no longer accepted.
    #[deprecated]
    #[must_use]
    pub fn is_ipv6_without_square_brackets(&self) -> bool {
        matches!(
            self,
            Self::Ipv6 {
                #[allow(deprecated)]
                without_square_brackets: true,
                ..
            }
        )
    }
}

impl std::net::ToSocketAddrs for Address {
    type Iter = std::vec::IntoIter<net::SocketAddr>;

    fn to_socket_addrs(&self) -> io::Result<Self::Iter> {
        match self {
            Self::Ipv4 { host, port } => (*host, *port)
                .to_socket_addrs()
                .map(|result| result.collect::<Vec<_>>().into_iter()),
            Self::Ipv6 { host, port, .. } => (*host, *port)
                .to_socket_addrs()
                .map(|result| result.collect::<Vec<_>>().into_iter()),
            Self::Dns { host, port } => (host.as_str(), *port).to_socket_addrs(),
            #[cfg(feature = "tor")]
            Self::Tor { .. } => Err(io::Error::other(
                "refusing to resolve Tor onion address via DNS",
            )),
            #[cfg(feature = "i2p")]
            Self::I2p { .. } => Err(io::Error::other("refusing to resolve I2P address via DNS")),
            Self::Iroh => Err(io::Error::other("refusing to resolve iroh address via DNS")),
        }
    }
}

impl Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ipv4 { host, port } => write!(f, "{host}:{port}"),
            Self::Ipv6 { host, port, .. } => write!(f, "[{host}]:{port}"),
            Self::Dns { host, port } => write!(f, "{host}:{port}"),
            #[cfg(feature = "tor")]
            Self::Tor { host, port } => write!(
                f,
                "{}:{port}",
                safelog::DisplayRedacted::display_unredacted(host)
            ),
            #[cfg(feature = "i2p")]
            Self::I2p { host, port } => write!(f, "{host}:{port}"),
            Self::Iroh => write!(f, "iroh"),
        }
    }
}

impl TryFrom<String> for Address {
    type Error = <Self as FromStr>::Err;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.parse()
    }
}

impl From<Address> for String {
    fn from(value: Address) -> Self {
        value.to_string()
    }
}

#[derive(thiserror::Error, Debug)]
pub enum ParseAddressError {
    #[error("missing port number")]
    NoPort,
    #[error("zero port number is not allowed")]
    ZeroPort,
    #[error("invalid port number: {0}")]
    Port(#[from] std::num::ParseIntError),
    #[error("unexpected port number")]
    UnexpectedPort,
    #[error(transparent)]
    Addr(#[from] std::net::AddrParseError),

    #[error(transparent)]
    Host(#[from] HostParseError),
}

impl FromStr for Address {
    type Err = ParseAddressError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.eq_ignore_ascii_case("iroh") {
            return Ok(Self::Iroh);
        }

        let (host, port) = match s.rsplit_once(':') {
            Some((host, _)) if host.eq_ignore_ascii_case("iroh") => {
                return Err(ParseAddressError::UnexpectedPort);
            }
            Some((host, port)) => (host, port.parse().map_err(ParseAddressError::Port)?),
            None => return Err(ParseAddressError::NoPort),
        };

        if let Some(host) = host
            .strip_prefix('[')
            .and_then(|host| host.strip_suffix(']'))
        {
            return Ok(Self::Ipv6 {
                host: host.parse::<Ipv6Addr>()?,
                port,
                #[allow(deprecated)]
                without_square_brackets: false,
            });
        }

        match host.parse()? {
            Host::Ip(IpAddr::V4(ip)) => Ok(Self::Ipv4 { host: ip, port }),
            Host::Ip(IpAddr::V6(ip)) => Ok(Self::Ipv6 {
                host: ip,
                port,
                #[allow(deprecated)]
                without_square_brackets: true,
            }),
            Host::Dns(host) => Ok(Self::Dns { host, port }),
            #[cfg(feature = "tor")]
            Host::Tor(host) => Ok(Self::Tor { host, port }),
            #[cfg(feature = "i2p")]
            Host::I2p(host) => Ok(Self::I2p { host, port }),
            Host::Iroh => Ok(Self::Iroh),
        }
    }
}

impl From<net::SocketAddr> for Address {
    fn from(addr: net::SocketAddr) -> Self {
        match addr {
            net::SocketAddr::V4(addr) => Self::Ipv4 {
                host: *addr.ip(),
                port: addr.port(),
            },
            net::SocketAddr::V6(addr) => Self::Ipv6 {
                host: *addr.ip(),
                port: addr.port(),
                #[allow(deprecated)]
                without_square_brackets: false,
            },
        }
    }
}

/// Connection link direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum Link {
    /// Outgoing connection.
    Outbound,
    /// Incoming connection.
    Inbound,
}

impl Link {
    /// Check if this is an outbound link.
    #[must_use]
    pub fn is_outbound(&self) -> bool {
        matches!(self, Self::Outbound)
    }

    /// Check if this is an inbound link.
    #[must_use]
    pub fn is_inbound(&self) -> bool {
        matches!(self, Self::Inbound)
    }
}

impl std::fmt::Display for Link {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Link::Outbound => write!(f, "outbound"),
            Link::Inbound => write!(f, "inbound"),
        }
    }
}

/// The network path a session transmits on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum NetworkPath {
    /// Directly to the peer, at the given socket address.
    Direct(net::SocketAddr),
    /// Through the relay server with the given URL.
    Relay(String),
}

impl fmt::Display for NetworkPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Direct(addr) => write!(f, "{addr}"),
            Self::Relay(url) => write!(f, "relay {url}"),
        }
    }
}

/// An established network connection with a peer.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Session {
    pub nid: NodeId,
    pub link: Link,
    /// The address that was dialed, or `iroh` for inbound sessions.
    pub addr: Address,
    /// The network path in use, once known. The peer may be reached by
    /// another route than [`Session::addr`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<NetworkPath>,
    pub state: State,
}

impl Session {
    /// Calls [`State::is_connected`] on the session state.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        self.state.is_connected()
    }
}

/// A seed for some repository, with metadata about its status.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Seed {
    /// The Node ID.
    pub nid: NodeId,
    /// Known addresses for this seed.
    pub addrs: Vec<KnownAddress>,
    /// The seed's session state, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    /// The seed's sync status, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<SyncStatus>,
}

impl Seed {
    /// Check if this is a "connected" seed.
    #[must_use]
    pub fn is_connected(&self) -> bool {
        matches!(self.state, Some(State::Connected { .. }))
    }

    /// Check if this seed is in sync with us.
    #[must_use]
    pub fn is_synced(&self) -> bool {
        matches!(self.sync, Some(SyncStatus::Synced { .. }))
    }

    #[must_use]
    pub fn new(
        nid: NodeId,
        addrs: Vec<KnownAddress>,
        state: Option<State>,
        sync: Option<SyncStatus>,
    ) -> Self {
        Self {
            nid,
            addrs,
            state,
            sync,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
/// Represents a set of seeds with associated metadata. Uses an RNG
/// underneath, so every iteration returns a different ordering.
#[serde(into = "Vec<Seed>", from = "Vec<Seed>")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub struct Seeds(
    #[cfg_attr(feature = "schemars", schemars(with = "Vec<Seed>"))]
    address::AddressBook<NodeId, Seed>,
);

impl Seeds {
    /// Create a new seeds list from an RNG.
    #[must_use]
    pub fn new(rng: fastrand::Rng) -> Self {
        Self(address::AddressBook::new(rng))
    }

    /// Insert a seed.
    pub fn insert(&mut self, seed: Seed) {
        self.0.insert(seed.nid, seed);
    }

    /// Check membership.
    pub fn contains(&self, nid: &NodeId) -> bool {
        self.0.contains_key(nid)
    }

    /// Number of seeds.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Check if there are any seeds.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Partitions the list of seeds into connected and disconnected seeds.
    /// Note that the disconnected seeds may be in a "connecting" state.
    pub fn partition(&self) -> (Vec<Seed>, Vec<Seed>) {
        self.iter().cloned().partition(|s| s.is_connected())
    }

    /// Return connected seeds.
    pub fn connected(&self) -> impl Iterator<Item = &Seed> {
        self.iter().filter(|s| s.is_connected())
    }

    /// Return all seeds.
    pub fn iter(&self) -> impl Iterator<Item = &Seed> {
        self.0.shuffled().map(|(_, v)| v)
    }

    /// Check if a seed is connected.
    pub fn is_connected(&self, nid: &NodeId) -> bool {
        self.0.get(nid).is_some_and(|s| s.is_connected())
    }

    /// Return a new seeds object with the given RNG.
    pub fn with(self, rng: fastrand::Rng) -> Self {
        Self(self.0.with(rng))
    }
}

impl From<Seeds> for Vec<Seed> {
    fn from(seeds: Seeds) -> Vec<Seed> {
        seeds.0.into_shuffled().map(|(_, v)| v).collect()
    }
}

impl From<Vec<Seed>> for Seeds {
    fn from(other: Vec<Seed>) -> Seeds {
        Seeds(address::AddressBook::from_iter(
            other.into_iter().map(|s| (s.nid, s)),
        ))
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "camelCase")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum FetchResult {
    Success {
        updated: Vec<RefUpdate>,
        namespaces: HashSet<NodeId>,
        clone: bool,
    },
    // TODO: Create enum for reason.
    Failed {
        reason: String,
    },
}

impl FetchResult {
    #[must_use]
    pub fn is_success(&self) -> bool {
        matches!(self, FetchResult::Success { .. })
    }

    #[must_use]
    pub fn success(self) -> Option<(Vec<RefUpdate>, HashSet<NodeId>)> {
        match self {
            Self::Success {
                updated,
                namespaces,
                ..
            } => Some((updated, namespaces)),
            _ => None,
        }
    }

    #[must_use]
    pub fn find_updated(&self, name: &git::fmt::RefStr) -> Option<RefUpdate> {
        let updated = match self {
            Self::Success { updated, .. } => Some(updated),
            _ => None,
        }?;
        updated.iter().find(|up| up.name() == name).cloned()
    }
}

/// Holds multiple fetch results.
#[derive(Clone, Debug, Default)]
pub struct FetchResults(Vec<(NodeId, FetchResult)>);

impl FetchResults {
    /// Push a fetch result.
    pub fn push(&mut self, nid: NodeId, result: FetchResult) {
        self.0.push((nid, result));
    }

    /// Check if the results contains the given NID.
    #[must_use]
    pub fn contains(&self, nid: &NodeId) -> bool {
        self.0.iter().any(|(n, _)| n == nid)
    }

    /// Get a node's result.
    #[must_use]
    pub fn get(&self, nid: &NodeId) -> Option<&FetchResult> {
        self.0.iter().find(|(n, _)| n == nid).map(|(_, r)| r)
    }

    /// Iterate over all fetch results.
    pub fn iter(&self) -> impl Iterator<Item = (&NodeId, &FetchResult)> {
        self.0.iter().map(|(nid, r)| (nid, r))
    }

    /// Iterate over successful fetches.
    pub fn success(&self) -> impl Iterator<Item = (&NodeId, &[RefUpdate], HashSet<NodeId>)> {
        self.0.iter().filter_map(|(nid, r)| {
            if let FetchResult::Success {
                updated,
                namespaces,
                ..
            } = r
            {
                Some((nid, updated.as_slice(), namespaces.clone()))
            } else {
                None
            }
        })
    }

    /// Iterate over failed fetches.
    pub fn failed(&self) -> impl Iterator<Item = (&NodeId, &str)> {
        self.0.iter().filter_map(|(nid, r)| {
            if let FetchResult::Failed { reason } = r {
                Some((nid, reason.as_str()))
            } else {
                None
            }
        })
    }
}

impl From<Vec<(NodeId, FetchResult)>> for FetchResults {
    fn from(value: Vec<(NodeId, FetchResult)>) -> Self {
        Self(value)
    }
}

impl Deref for FetchResults {
    type Target = [(NodeId, FetchResult)];

    fn deref(&self) -> &Self::Target {
        self.0.as_slice()
    }
}

impl IntoIterator for FetchResults {
    type Item = (NodeId, FetchResult);
    type IntoIter = std::vec::IntoIter<(NodeId, FetchResult)>;

    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// Error returned by [`Handle`] functions.
#[derive(thiserror::Error, Debug)]
pub enum Error {
    #[error("i/o: {0}")]
    Io(#[from] io::Error),
    #[error("node: {0}")]
    Node(String),
    #[error("timed out reading from control socket")]
    TimedOut,
    #[error("failed to open node control socket {0:?} ({1})")]
    Connect(PathBuf, io::ErrorKind),
    #[error("command error: {reason}")]
    Command { reason: String },
    #[error("received invalid json `{response}` in response to command: {error}")]
    InvalidJson {
        response: String,
        error: json::Error,
    },
    #[error("received empty response for command")]
    EmptyResponse,
}

impl Error {
    /// Check if the error is due to the not being able to connect to the local node.
    #[must_use]
    pub fn is_connection_err(&self) -> bool {
        matches!(self, Self::Connect { .. })
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "status")]
#[cfg_attr(feature = "schemars", derive(schemars::JsonSchema))]
pub enum ConnectResult {
    Connected,
    Disconnected { reason: String },
}

/// A handle to send commands to the node or request information.
pub trait Handle: Clone + Sync + Send {
    /// The peer sessions type.
    type Sessions;
    type Events: IntoIterator<Item = Self::Event>;
    type Event;
    /// The error returned by all methods.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Get the local Node ID.
    fn nid(&self) -> Result<NodeId, Self::Error>;
    /// Check if the node is running.
    fn is_running(&self) -> bool;
    /// Get the node's bound listen addresses.
    fn listen_addrs(&self) -> Result<Vec<net::SocketAddr>, Self::Error>;
    /// Get the current node configuration.
    fn config(&self) -> Result<config::Config, Self::Error>;
    /// Connect to a peer.
    fn connect(
        &mut self,
        node: NodeId,
        addr: Address,
        opts: ConnectOptions,
    ) -> Result<ConnectResult, Self::Error>;
    /// Disconnect from a peer.
    fn disconnect(&mut self, node: NodeId) -> Result<(), Self::Error>;

    /// Look up the seeds of a given repository in the routing table
    /// and report sync status for `namespaces`.
    fn seeds_for(
        &mut self,
        id: RepoId,
        namespaces: impl IntoIterator<Item = PublicKey>,
    ) -> Result<Seeds, Self::Error>;

    /// Fetch a repository from the network.
    fn fetch(
        &mut self,
        id: RepoId,
        from: NodeId,
        timeout: time::Duration,
        signed_references_minimum_feature_level: Option<FeatureLevel>,
    ) -> Result<FetchResult, Self::Error>;
    /// Start seeding the given repo. May update the scope. Does nothing if the
    /// repo is already seeded.
    fn seed(&mut self, id: RepoId, scope: policy::Scope) -> Result<bool, Self::Error>;
    /// Start following the given peer.
    fn follow(&mut self, id: NodeId, alias: Option<Alias>) -> Result<bool, Self::Error>;
    /// Set the following policy to block for the given peer.
    fn block(&mut self, id: NodeId) -> Result<bool, Self::Error>;
    /// Un-seed the given repo and delete it from storage.
    fn unseed(&mut self, id: RepoId) -> Result<bool, Self::Error>;
    /// Unfollow the given peer.
    fn unfollow(&mut self, id: NodeId) -> Result<bool, Self::Error>;

    /// Notify the service that a repository has been updated, and references
    /// for the given `namespaces` should be announced over the network.
    fn announce_refs_for(
        &mut self,
        id: RepoId,
        namespaces: impl IntoIterator<Item = PublicKey>,
    ) -> Result<RefsAt, Self::Error>;

    /// Announce local inventory.
    fn announce_inventory(&mut self) -> Result<(), Self::Error>;
    /// Notify the service that our inventory was updated with the given repository.
    fn add_inventory(&mut self, rid: RepoId) -> Result<bool, Self::Error>;
    /// Ask the service to shutdown.
    fn shutdown(self) -> Result<(), Self::Error>;
    /// Query the peer session state.
    fn sessions(&self) -> Result<Self::Sessions, Self::Error>;
    /// Query the state of a peer session. Returns [`None`] if no session was found.
    fn session(&self, node: NodeId) -> Result<Option<Session>, Self::Error>;
    /// Subscribe to node events.
    fn subscribe(&self, timeout: time::Duration) -> Result<Self::Events, Self::Error>;
    /// Return debug information as a JSON value.
    fn debug(&self) -> Result<json::Value, Self::Error>;
}

/// Iterator of results `T` when passing a [`Command`] to [`Node::call`].
///
/// The iterator blocks for a `timeout` duration, returning [`Error::TimedOut`]
/// if the duration is reached.
pub struct LineIter<T> {
    stream: BufReader<UnixStream>,
    timeout: time::Duration,
    witness: PhantomData<T>,
}

impl<T: DeserializeOwned> Iterator for LineIter<T> {
    type Item = Result<T, Error>;

    fn next(&mut self) -> Option<Self::Item> {
        let mut l = String::new();

        self.stream
            .get_ref()
            .set_read_timeout(Some(self.timeout))
            .ok();

        match self.stream.read_line(&mut l) {
            Ok(0) => None,
            Ok(_) => {
                let result: CommandResult<T> = match json::from_str(&l) {
                    Err(e) => {
                        return Some(Err(Error::InvalidJson {
                            response: l.clone(),
                            error: e,
                        }));
                    }
                    Ok(result) => result,
                };
                match result {
                    CommandResult::Okay(result) => Some(Ok(result)),
                    CommandResult::Error { reason } => Some(Err(Error::Command { reason })),
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Some(Err(Error::TimedOut))
            }
            Err(e) => Some(Err(Error::Io(e))),
        }
    }
}

/// Node controller.
#[derive(Debug, Clone)]
pub struct Node {
    socket: PathBuf,
}

impl Node {
    /// Connect to the node, via the socket at the given path.
    pub fn new<P: AsRef<Path>>(path: P) -> Self {
        Self {
            socket: path.as_ref().to_path_buf(),
        }
    }

    /// Call a command on the node.
    pub fn call<T: DeserializeOwned + Send + 'static>(
        &self,
        cmd: Command,
        timeout: time::Duration,
    ) -> Result<LineIter<T>, Error> {
        let mut stream = UnixStream::connect(&self.socket)
            .map_err(|e| Error::Connect(self.socket.clone(), e.kind()))?;
        cmd.to_writer(&mut stream)?;
        Ok(LineIter {
            stream: BufReader::new(stream),
            timeout,
            witness: PhantomData,
        })
    }

    /// Announce refs of the given `rid` to the given seeds.
    /// Waits for the seeds to acknowledge the refs or times out if no acknowledgments are received
    /// within the given time.
    pub fn announce(
        &mut self,
        rid: RepoId,
        namespaces: impl IntoIterator<Item = PublicKey>,
        timeout: time::Duration,
        mut announcer: sync::Announcer,
        mut report: impl FnMut(&NodeId, sync::announce::Progress),
    ) -> Result<sync::AnnouncerResult, Error> {
        let mut events = self.subscribe(timeout)?;
        let refs = self.announce_refs_for(rid, namespaces)?;

        let started = time::Instant::now();

        loop {
            let Some(e) = events.next() else {
                // Consider the announcement as timed out if there are no more
                // events
                return Ok(announcer.timed_out());
            };
            let elapsed = started.elapsed();
            if elapsed >= timeout {
                return Ok(announcer.timed_out());
            }
            match e {
                Ok(Event::RefsSynced {
                    remote,
                    rid: rid_,
                    at,
                }) if rid == rid_ && refs.at == at => {
                    log::debug!(target: "radicle", "Received {e:?}");
                    match announcer.synced_with(remote, elapsed) {
                        ControlFlow::Continue(progress) => {
                            report(&remote, progress);
                        }
                        ControlFlow::Break(finished) => {
                            return Ok(finished.into());
                        }
                    }
                }
                Ok(_) => {}

                Err(Error::TimedOut) => {
                    return Ok(announcer.timed_out());
                }
                Err(e) => return Err(e),
            }
            // Ensure that the announcer is still waiting for nodes to be
            // in-sync with
            announcer = match announcer.can_continue() {
                ControlFlow::Continue(cont) => cont,
                ControlFlow::Break(finished) => return Ok(finished.into()),
            };
        }
    }
}

// TODO(finto): repo_policies, node_policies, and routing should all
// attempt to return iterators instead of allocating vecs.
impl Handle for Node {
    type Sessions = Vec<Session>;
    type Events = LineIter<Event>;
    type Event = Result<Event, Error>;
    type Error = Error;

    fn nid(&self) -> Result<NodeId, Error> {
        self.call::<NodeId>(Command::NodeId, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)?
    }

    fn listen_addrs(&self) -> Result<Vec<net::SocketAddr>, Error> {
        self.call::<Vec<net::SocketAddr>>(Command::ListenAddrs, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)?
    }

    fn is_running(&self) -> bool {
        let Ok(mut lines) = self.call::<Success>(Command::Status, DEFAULT_TIMEOUT) else {
            return false;
        };

        let Some(Ok(_)) = lines.next() else {
            return false;
        };
        true
    }

    fn config(&self) -> Result<config::Config, Error> {
        self.call::<config::Config>(Command::Config, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)?
    }

    fn connect(
        &mut self,
        nid: NodeId,
        addr: Address,
        opts: ConnectOptions,
    ) -> Result<ConnectResult, Error> {
        let timeout = opts.timeout;
        let result = self
            .call::<ConnectResult>(
                Command::Connect {
                    addr: ConnectAddress::new(nid, addr),
                    opts,
                },
                timeout,
            )?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(result)
    }

    fn disconnect(&mut self, nid: NodeId) -> Result<(), Self::Error> {
        self.call::<ConnectResult>(Command::Disconnect { nid }, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(())
    }

    fn seeds_for(
        &mut self,
        rid: RepoId,
        namespaces: impl IntoIterator<Item = PublicKey>,
    ) -> Result<Seeds, Error> {
        let seeds = self
            .call::<Seeds>(
                Command::SeedsFor {
                    rid,
                    namespaces: HashSet::from_iter(namespaces),
                },
                DEFAULT_TIMEOUT,
            )?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(seeds.with(profile::env::rng()))
    }

    fn fetch(
        &mut self,
        rid: RepoId,
        from: NodeId,
        timeout: time::Duration,
        signed_references_minimum_feature_level: Option<FeatureLevel>,
    ) -> Result<FetchResult, Error> {
        let result = self
            .call(
                Command::Fetch {
                    rid,
                    nid: from,
                    timeout,
                    signed_references_minimum_feature_level,
                },
                DEFAULT_TIMEOUT.max(timeout),
            )?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(result)
    }

    fn follow(&mut self, nid: NodeId, alias: Option<Alias>) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::Follow { nid, alias }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn block(&mut self, nid: NodeId) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::Block { nid }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn seed(&mut self, rid: RepoId, scope: policy::Scope) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::Seed { rid, scope }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn unfollow(&mut self, nid: NodeId) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::Unfollow { nid }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn unseed(&mut self, rid: RepoId) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::Unseed { rid }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn announce_refs_for(
        &mut self,
        rid: RepoId,
        namespaces: impl IntoIterator<Item = PublicKey>,
    ) -> Result<RefsAt, Error> {
        let refs: RefsAt = self
            .call(
                Command::AnnounceRefsFor {
                    rid,
                    namespaces: HashSet::from_iter(namespaces),
                },
                DEFAULT_TIMEOUT,
            )?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(refs)
    }

    fn announce_inventory(&mut self) -> Result<(), Error> {
        self.call::<Success>(Command::AnnounceInventory, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)??;
        Ok(())
    }

    fn add_inventory(&mut self, rid: RepoId) -> Result<bool, Error> {
        let mut lines = self.call::<Success>(Command::AddInventory { rid }, DEFAULT_TIMEOUT)?;
        let response = lines.next().ok_or(Error::EmptyResponse)??;

        Ok(response.updated)
    }

    fn subscribe(&self, timeout: time::Duration) -> Result<LineIter<Event>, Error> {
        self.call(Command::Subscribe, timeout)
    }

    fn sessions(&self) -> Result<Self::Sessions, Error> {
        let sessions = self
            .call::<Vec<Session>>(Command::Sessions, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(sessions)
    }

    fn session(&self, nid: NodeId) -> Result<Option<Session>, Error> {
        let session = self
            .call::<Option<Session>>(Command::Session { nid }, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse)??;

        Ok(session)
    }

    fn debug(&self) -> Result<json::Value, Self::Error> {
        let debug = self
            .call::<json::Value>(Command::Debug, DEFAULT_TIMEOUT)?
            .next()
            .ok_or(Error::EmptyResponse {})??;

        Ok(debug)
    }

    fn shutdown(self) -> Result<(), Error> {
        for line in self.call::<Success>(Command::Shutdown, DEFAULT_TIMEOUT)? {
            line?;
        }
        // Wait until the shutdown has completed.
        while self.is_running() {
            thread::sleep(time::Duration::from_secs(1));
        }
        Ok(())
    }
}

/// A trait for different sources which can potentially return an alias.
pub trait AliasStore {
    /// Returns alias of a `NodeId`.
    fn alias(&self, nid: &NodeId) -> Option<Alias>;

    /// Return all the [`NodeId`]s that match the `alias`.
    ///
    /// Note that the implementation may choose to allow the alias to be a
    /// substring for more dynamic queries, thus a `BTreeMap` is returned to return
    /// the full [`Alias`] and matching [`NodeId`]s.
    fn reverse_lookup(&self, alias: &Alias) -> BTreeMap<Alias, BTreeSet<NodeId>>;
}

impl AliasStore for HashMap<NodeId, Alias> {
    fn alias(&self, nid: &NodeId) -> Option<Alias> {
        self.get(nid).map(ToOwned::to_owned)
    }

    fn reverse_lookup(&self, needle: &Alias) -> BTreeMap<Alias, BTreeSet<NodeId>> {
        self.iter()
            .fold(BTreeMap::new(), |mut result, (node, alias)| {
                if alias.contains(needle.as_str()) {
                    let nodes = result.entry(alias.clone()).or_default();
                    nodes.insert(*node);
                }
                result
            })
    }
}

#[cfg(test)]
pub(crate) mod properties {
    use std::collections::BTreeSet;

    use crate::node::{Alias, NodeId};
    use crate::test::arbitrary;

    use super::AliasStore;

    pub struct AliasInput {
        short: (Alias, BTreeSet<NodeId>),
        long: (Alias, BTreeSet<NodeId>),
    }

    impl AliasInput {
        pub fn new() -> Self {
            let short = arbitrary::r#gen::<Alias>(0);
            let long = {
                // Ensure we have a second, unique alias
                let mut a = short.to_string();
                a.push_str(arbitrary::r#gen::<Alias>(1).as_str());
                Alias::new(a)
            };

            Self {
                short: (
                    short,
                    arbitrary::array_distinct::<3, _>().into_iter().collect(),
                ),
                long: (
                    long,
                    arbitrary::array_distinct::<2, _>().into_iter().collect(),
                ),
            }
        }

        pub fn short(&self) -> &(Alias, BTreeSet<NodeId>) {
            &self.short
        }

        pub fn long(&self) -> &(Alias, BTreeSet<NodeId>) {
            &self.long
        }
    }

    /// Given the `AliasInput` ensure that the lookup of `NodeId`s for two
    /// aliases works as intended.
    ///
    /// The `short` alias is a prefix of the `long` alias, so when looking up
    /// the `short` alias, both sets of results will return. For the `long`
    /// alias, only its results will return.
    ///
    /// It is also expected that the lookup is case-insensitive.
    pub fn test_reverse_lookup(store: &impl AliasStore, AliasInput { short, long }: AliasInput) {
        let (short, short_ids) = short;
        let (long, long_ids) = long;
        let first = store.reverse_lookup(&short);
        // We get back the results for `short`
        assert_eq!(first.get(&short), Some(&short_ids),);
        // We also get back the results for `long` since `short` is a prefix of it
        assert_eq!(first.get(&long), Some(&long_ids));

        let second = store.reverse_lookup(&long);
        // We do not get back a result for `short` since it is only a suffix of `long`
        assert_eq!(second.get(&short), None);
        assert_eq!(second.get(&long), Some(&long_ids));

        let mixed_case = Alias::new(
            short
                .as_str()
                .chars()
                .enumerate()
                .map(|(i, c)| {
                    if i % 2 == 0 {
                        c.to_ascii_uppercase()
                    } else {
                        c.to_ascii_lowercase()
                    }
                })
                .collect::<String>(),
        );
        let upper = store.reverse_lookup(&mixed_case);
        assert!(upper.contains_key(&short));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use super::*;
    use crate::assert_matches;

    #[test]
    fn user_agent() {
        assert!(UserAgent::from_str("/radicle:1.0.0/").is_ok());
        assert!(UserAgent::from_str("/radicle:1.0.0/heartwood:0.9/").is_ok());
        assert!(UserAgent::from_str("/radicle:1.0.0/heartwood:0.9/rust:1.77/").is_ok());
        assert!(UserAgent::from_str("/radicle:1.0.0-rc.1/").is_ok());
        assert!(UserAgent::from_str("/radicle:1.0.0-rc.1/").is_ok());
        assert!(UserAgent::from_str("/radicle:@a.b.c/").is_ok());
        assert!(UserAgent::from_str("/radicle/").is_ok());
        assert!(UserAgent::from_str("/rad/icle/").is_ok());
        assert!(UserAgent::from_str("/rad:ic/le/").is_ok());
        assert!(UserAgent::from_str("/heartwood:1.8.0-6-gf223afd9d-dirty/").is_ok());

        assert!(UserAgent::from_str("/:/").is_err());
        assert!(UserAgent::from_str("//").is_err());
        assert!(UserAgent::from_str("").is_err());
        assert!(UserAgent::from_str("radicle:1.0.0/").is_err());
        assert!(UserAgent::from_str("/radicle:1.0.0").is_err());
        assert!(UserAgent::from_str("/radi cle:1.0/").is_err());
        assert!(UserAgent::from_str("/radi\ncle:1.0/").is_err());
    }

    #[test]
    fn alias() {
        assert!(Alias::from_str("cloudhead").is_ok());
        assert!(Alias::from_str("cloud-head").is_ok());
        assert!(Alias::from_str("cl0ud.h3ad$__").is_ok());
        assert!(Alias::from_str("©loudhèâd").is_ok());

        assert!(Alias::from_str("").is_err());
        assert!(Alias::from_str(" ").is_err());
        assert!(Alias::from_str("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa").is_err());
        assert!(Alias::from_str("cloud\0head").is_err());
        assert!(Alias::from_str("cloud head").is_err());
        assert!(Alias::from_str("cloudhead\n").is_err());
    }

    #[test]
    fn address() {
        assert!(Address::from_str("127.0.0.1:8776").is_ok());
        assert!(Address::from_str("[::1]:8776").is_ok());
        assert!(Address::from_str("[::ffff:127.0.0.1]:8776").is_ok());
        assert!(Address::from_str("localhost:8776").is_ok());
        assert!(Address::from_str("::1:8776").is_ok()); // Backwards-compatibility

        assert!(Address::from_str("").is_err());
        assert!(Address::from_str(":").is_err());
        assert!(Address::from_str("127.0.0.1").is_err());
        assert!(Address::from_str("127.0.0.1:xyz").is_err());
        assert!(Address::from_str("[invalid]:8776").is_err());
        assert!(Address::from_str("[127.0.0.1]:8776").is_err());
    }

    #[test]
    fn command_result() {
        #[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
        struct Test {
            value: u32,
        }

        assert_eq!(json::to_string(&CommandResult::Okay(true)).unwrap(), "true");
        assert_eq!(
            json::to_string(&CommandResult::Okay(Test { value: 42 })).unwrap(),
            "{\"value\":42}"
        );
        assert_eq!(
            json::from_str::<CommandResult<Test>>("{\"value\":42}").unwrap(),
            CommandResult::Okay(Test { value: 42 })
        );
        assert_eq!(json::to_string(&CommandResult::ok()).unwrap(), "{}");
        assert_eq!(
            json::to_string(&CommandResult::updated(true)).unwrap(),
            "{\"updated\":true}"
        );
        assert_eq!(
            json::to_string(&CommandResult::error(io::Error::from(
                io::ErrorKind::NotFound
            )))
            .unwrap(),
            "{\"error\":\"entity not found\"}"
        );

        json::from_str::<CommandResult<State>>(
            &serde_json::to_string(&CommandResult::Okay(State::Connected {
                since: LocalTime::now(),
                ping: Default::default(),
                latencies: VecDeque::default(),
                stable: false,
            }))
            .unwrap(),
        )
        .unwrap();

        assert_matches!(
            json::from_str::<CommandResult<State>>(
                r#"{"connected":{"since":1699636852107,"fetching":[]}}"#
            ),
            Ok(CommandResult::Okay(_))
        );
        assert_matches!(
            json::from_str::<CommandResult<Seeds>>(
                r#"[{"nid":"z6MksmpU5b1dS7oaqF2bHXhQi1DWy2hB7Mh9CuN7y1DN6QSz","addrs":[{"addr":"seed.radicle.example.com:8776","source":"peer","lastSuccess":1699983994234,"lastAttempt":1699983994000,"banned":false}],"state":{"connected":{"since":1699983994,"fetching":[]}}}]"#
            ),
            Ok(CommandResult::Okay(_))
        );
    }
}
