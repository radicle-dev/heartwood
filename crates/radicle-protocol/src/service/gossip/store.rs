use std::num::TryFromIntError;
use std::{fmt, io};

use radicle::crypto::Signature;
use sqlite as sql;
use thiserror::Error;

use crate::service::filter::Filter;
use crate::service::message::{
    Announcement, AnnouncementMessage, InventoryAnnouncement, NodeAnnouncement, RefsAnnouncement,
};
use crate::wire;
use crate::wire::{Decode as _, Encode as _};
use radicle::node::Database;
use radicle::node::NodeId;
use radicle::prelude::Timestamp;

#[derive(Error, Debug)]
pub enum Error {
    /// An Internal error.
    #[error("internal error: {0}")]
    Internal(#[from] sql::Error),
    #[cfg(feature = "unstable-sha256")]
    #[error(transparent)]
    Routing(#[from] radicle::node::routing::Error),
    /// Unit overflow.
    #[error("unit overflow:: {0}")]
    UnitOverflow(#[from] TryFromIntError),
}

/// Unique announcement identifier.
pub type AnnouncementId = u64;

/// Maximum number of stored messages examined in one replay step.
pub const REPLAY_BATCH_SIZE: usize = 128;

/// Position in replay order. Multiple repositories can have the same timestamp,
/// announcer and type, so include SQLite's implicit index tie-breaker.
#[derive(Clone, Debug)]
pub struct Cursor {
    time: Timestamp,
    node: String,
    priority: i64,
    id: i64,
}

impl Cursor {
    #[must_use]
    pub fn new(time: Timestamp) -> Self {
        Self {
            time,
            node: String::new(),
            priority: 0,
            id: 0,
        }
    }

    fn rows<'a>(
        &self,
        db: &'a Database,
        until: Timestamp,
    ) -> Result<sql::CursorWithOwnership<'a>, Error> {
        let mut stmt = db.prepare(
            "SELECT rowid, node, repo, type, message, signature, timestamp,
                    -- Introduce the node before its inventory and refs at the same timestamp.
                    CASE type
                        WHEN 'node' THEN 0
                        WHEN 'inventory' THEN 1
                        ELSE 2
                    END AS priority
             FROM announcements
             WHERE (timestamp, node, priority, rowid) > (?1, ?2, ?3, ?4) AND timestamp < ?5
             ORDER BY timestamp, node, priority, rowid",
        )?;
        stmt.bind((1, &self.time))?;
        stmt.bind((2, self.node.as_str()))?;
        stmt.bind((3, self.priority))?;
        stmt.bind((4, self.id))?;
        stmt.bind((5, &until))?;
        Ok(stmt.into_iter())
    }
}

/// A page can be empty even when there are more rows to examine.
pub struct Page {
    pub entries: Vec<Result<Announcement, Error>>,
    pub next: Option<Cursor>,
}

/// A database that has access to historical gossip messages.
/// Keeps track of the latest received gossip messages for each node.
/// Grows linearly with the number of nodes on the network.
pub trait Store {
    /// Prune announcements older than the cutoff time.
    fn prune(&mut self, cutoff: Timestamp) -> Result<usize, Error>;

    /// Get the timestamp of the last announcement in the store.
    fn last(&self) -> Result<Option<Timestamp>, Error>;

    /// Process an announcement for the given node.
    /// Returns `true` if the timestamp was updated or the announcement wasn't there before.
    fn announced(
        &mut self,
        nid: &NodeId,
        ann: &Announcement,
    ) -> Result<Option<AnnouncementId>, Error>;

    /// Apply SHA-256 routes from inventories cached by a SHA-1-only build.
    #[cfg(feature = "unstable-sha256")]
    fn reconcile_sha256(&mut self, local: &NodeId) -> Result<(), Error>;

    /// Set whether or not a message should be relayed.
    fn set_relay(&mut self, id: AnnouncementId, relay: RelayStatus) -> Result<(), Error>;

    /// Return messages that should be relayed.
    fn relays(&mut self, now: Timestamp) -> Result<Vec<(AnnouncementId, Announcement)>, Error>;

    /// Scan a bounded number of rows, including those rejected by the filter.
    fn page(&self, filter: &Filter, cursor: Cursor, until: Timestamp) -> Result<Page, Error>;

    /// Get all the latest gossip messages of all nodes, filtered by inventory filter and
    /// announcement timestamps.
    fn filtered<'a>(
        &'a self,
        filter: &'a Filter,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Box<dyn Iterator<Item = Result<Announcement, Error>> + 'a>, Error>;
}

impl Store for Database {
    fn prune(&mut self, cutoff: Timestamp) -> Result<usize, Error> {
        let mut stmt = self
            .db
            .prepare("DELETE FROM `announcements` WHERE timestamp < ?1")?;

        stmt.bind((1, &cutoff))?;
        stmt.next()?;

        Ok(self.db.change_count())
    }

    fn last(&self) -> Result<Option<Timestamp>, Error> {
        let stmt = self
            .db
            .prepare("SELECT MAX(timestamp) AS latest FROM `announcements`")?;

        if let Some(Ok(row)) = stmt.into_iter().next() {
            return match row.try_read::<Option<i64>, _>(0)? {
                Some(i) => Ok(Some(Timestamp::try_from(i)?)),
                None => Ok(None),
            };
        }
        Ok(None)
    }

    fn announced(
        &mut self,
        nid: &NodeId,
        ann: &Announcement,
    ) -> Result<Option<AnnouncementId>, Error> {
        let mut stmt = self.db.prepare(
            "INSERT INTO `announcements` (node, repo, type, message, signature, timestamp, sha256_pending)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT DO UPDATE
             SET message = ?4, signature = ?5, timestamp = ?6, sha256_pending = ?7
             WHERE timestamp < ?6
             RETURNING rowid",
        )?;
        stmt.bind((1, nid))?;

        match &ann.message {
            AnnouncementMessage::Node(msg) => {
                stmt.bind((2, sql::Value::String(String::new())))?;
                stmt.bind((3, &GossipType::Node))?;
                stmt.bind((4, &msg.encode_to_vec()[..]))?;
            }
            AnnouncementMessage::Refs(msg) => {
                stmt.bind((2, &msg.rid))?;
                stmt.bind((3, &GossipType::Refs))?;
                stmt.bind((4, &msg.encode_to_vec()[..]))?;
            }
            AnnouncementMessage::Inventory(msg) => {
                stmt.bind((2, sql::Value::String(String::new())))?;
                stmt.bind((3, &GossipType::Inventory))?;
                stmt.bind((4, &msg.encode_to_vec()[..]))?;
            }
        }
        stmt.bind((5, sql::Value::Binary(ann.signature.to_vec())))?;
        stmt.bind((6, &ann.message.timestamp()))?;
        // A SHA-1-only inventory can also withdraw previously known SHA-256 routes.
        let pending = !cfg!(feature = "unstable-sha256")
            && matches!(ann.message, AnnouncementMessage::Inventory(_));
        stmt.bind((7, i64::from(pending)))?;

        if let Some(row) = stmt.into_iter().next() {
            let row = row?;
            let id = row.try_read::<i64, _>("rowid")?;

            Ok(Some(id as AnnouncementId))
        } else {
            Ok(None)
        }
    }

    #[cfg(feature = "unstable-sha256")]
    fn reconcile_sha256(&mut self, local: &NodeId) -> Result<(), Error> {
        use radicle::git::ObjectFormat;
        use radicle::node::routing::Store as _;
        use std::collections::BTreeSet;

        // Only restore routes for known peers. Local routes come from storage.
        // Stream the cache instead of loading the whole network into memory.
        let db = self.clone();
        let mut stmt = db.prepare(
            "SELECT node, message FROM announcements
             JOIN nodes ON nodes.id = announcements.node
             WHERE sha256_pending = 1 AND node <> ?",
        )?;
        stmt.bind((1, local))?;
        for row in stmt.into_iter() {
            let row = row?;
            let node = row.try_read::<NodeId, _>("node")?;
            let inventory = match row.try_read::<InventoryAnnouncement, _>("message") {
                Ok(inventory) => inventory,
                Err(err) => {
                    log::warn!("Skipping unreadable cached inventory from {node}: {err}");
                    continue;
                }
            };
            let included = inventory
                .inventory
                .iter()
                .filter(|id| id.object_format() == ObjectFormat::Sha256)
                .copied()
                .collect::<BTreeSet<_>>();
            let mut removed = Vec::new();
            for id in self.get_inventory(&node)? {
                if id.object_format() == ObjectFormat::Sha256
                    && !included.contains(&id)
                    // A more recent refs announcement can establish a new route.
                    && self.entry(&id, &node)?.is_some_and(|t| t <= inventory.timestamp)
                {
                    removed.push(id);
                }
            }
            if !removed.is_empty() {
                self.remove_inventories(&removed, &node)?;
            }
            if !included.is_empty() {
                self.add_inventory(&included, node, inventory.timestamp)?;
            }
        }
        // Initialization runs before receiving gossip. Retrying after an
        // interrupted reconciliation is safe because route updates are idempotent.
        self.execute("UPDATE announcements SET sha256_pending = 0 WHERE sha256_pending = 1")?;
        Ok(())
    }

    fn set_relay(&mut self, id: AnnouncementId, relay: RelayStatus) -> Result<(), Error> {
        let mut stmt = self.db.prepare(
            "UPDATE announcements
             SET relay = ?1
             WHERE rowid = ?2",
        )?;
        stmt.bind((1, relay))?;
        stmt.bind((2, id as i64))?;
        stmt.next()?;

        Ok(())
    }

    fn relays(&mut self, now: Timestamp) -> Result<Vec<(AnnouncementId, Announcement)>, Error> {
        let mut stmt = self.db.prepare(
            "UPDATE announcements
             SET relay = ?1
             WHERE relay IS ?2
             RETURNING rowid, node, type, message, signature, timestamp",
        )?;
        stmt.bind((1, RelayStatus::RelayedAt(now)))?;
        stmt.bind((2, RelayStatus::Relay))?;

        let mut rows = stmt
            .into_iter()
            .filter_map(|row| parse::announcement(row).transpose())
            .collect::<Result<Vec<_>, _>>()?;

        // Nb. Manually sort by insertion order, because we can't use `ORDER BY` with `RETURNING`
        // as of SQLite 3.45.
        rows.sort_by_key(|(id, _)| *id);

        Ok(rows)
    }

    fn page(&self, filter: &Filter, cursor: Cursor, until: Timestamp) -> Result<Page, Error> {
        let mut entries = Vec::new();
        let mut next = None;
        for (i, row) in cursor
            .rows(self, until)?
            .take(REPLAY_BATCH_SIZE)
            .enumerate()
        {
            let row = row?;
            if i + 1 == REPLAY_BATCH_SIZE {
                next = Some(Cursor {
                    time: row.try_read("timestamp")?,
                    node: row.try_read::<&str, _>("node")?.to_owned(),
                    priority: row.try_read("priority")?,
                    id: row.try_read("rowid")?,
                });
            }
            if let Some(entry) = parse::filtered(row, filter).transpose() {
                entries.push(entry);
            }
        }
        Ok(Page { entries, next })
    }

    fn filtered<'a>(
        &'a self,
        filter: &'a Filter,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Box<dyn Iterator<Item = Result<Announcement, Error>> + 'a>, Error> {
        let rows = Cursor::new(from).rows(self, to)?;
        Ok(Box::new(rows.filter_map(move |row| {
            row.map_err(Error::from)
                .and_then(|row| parse::filtered(row, filter))
                .transpose()
        })))
    }
}

impl TryFrom<&sql::Value> for NodeAnnouncement {
    type Error = sql::Error;

    fn try_from(value: &sql::Value) -> Result<Self, Self::Error> {
        match value {
            sql::Value::Binary(bytes) => {
                let mut reader = io::Cursor::new(bytes);
                NodeAnnouncement::decode(&mut reader).map_err(wire::Error::into)
            }
            sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::String(_)
            | sql::Value::Null => Err(sql::Error {
                code: None,
                message: Some("sql: invalid type for node announcement".to_owned()),
            }),
        }
    }
}

impl TryFrom<&sql::Value> for RefsAnnouncement {
    type Error = sql::Error;

    fn try_from(value: &sql::Value) -> Result<Self, Self::Error> {
        match value {
            sql::Value::Binary(bytes) => {
                let mut reader = io::Cursor::new(bytes);
                RefsAnnouncement::decode(&mut reader).map_err(wire::Error::into)
            }
            sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::String(_)
            | sql::Value::Null => Err(sql::Error {
                code: None,
                message: Some("sql: invalid type for refs announcement".to_owned()),
            }),
        }
    }
}

impl TryFrom<&sql::Value> for InventoryAnnouncement {
    type Error = sql::Error;

    fn try_from(value: &sql::Value) -> Result<Self, Self::Error> {
        match value {
            sql::Value::Binary(bytes) => {
                let mut reader = io::Cursor::new(bytes);
                InventoryAnnouncement::decode(&mut reader).map_err(wire::Error::into)
            }
            sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::String(_)
            | sql::Value::Null => Err(sql::Error {
                code: None,
                message: Some("sql: invalid type for inventory announcement".to_owned()),
            }),
        }
    }
}

impl From<wire::Error> for sql::Error {
    fn from(other: wire::Error) -> Self {
        sql::Error {
            code: None,
            message: Some(other.to_string()),
        }
    }
}

/// Message relay status.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelayStatus {
    Relay,
    DontRelay,
    RelayedAt(Timestamp),
}

impl sql::BindableWithIndex for RelayStatus {
    fn bind<I: sql::ParameterIndex>(self, stmt: &mut sql::Statement<'_>, i: I) -> sql::Result<()> {
        match self {
            Self::Relay => sql::Value::Null.bind(stmt, i),
            Self::DontRelay => sql::Value::Integer(-1).bind(stmt, i),
            Self::RelayedAt(t) => t.bind(stmt, i),
        }
    }
}

/// Type of gossip message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GossipType {
    Refs,
    Node,
    Inventory,
}

impl fmt::Display for GossipType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refs => write!(f, "refs"),
            Self::Node => write!(f, "node"),
            Self::Inventory => write!(f, "inventory"),
        }
    }
}

impl sql::BindableWithIndex for &GossipType {
    fn bind<I: sql::ParameterIndex>(self, stmt: &mut sql::Statement<'_>, i: I) -> sql::Result<()> {
        self.to_string().as_str().bind(stmt, i)
    }
}

impl TryFrom<&sql::Value> for GossipType {
    type Error = sql::Error;

    fn try_from(value: &sql::Value) -> Result<Self, Self::Error> {
        match value {
            sql::Value::String(s) => match s.as_str() {
                "refs" => Ok(Self::Refs),
                "node" => Ok(Self::Node),
                "inventory" => Ok(Self::Inventory),
                other => Err(sql::Error {
                    code: None,
                    message: Some(format!("unknown gossip type '{other}'")),
                }),
            },
            sql::Value::Binary(_)
            | sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::Null => Err(sql::Error {
                code: None,
                message: Some("sql: invalid type for gossip type".to_owned()),
            }),
        }
    }
}

mod parse {
    use super::*;

    pub fn filtered(row: sql::Row, filter: &Filter) -> Result<Option<Announcement>, Error> {
        // Check the stored repository ID before decoding the signed payload.
        if row.try_read::<GossipType, _>("type")? == GossipType::Refs
            && !radicle::sql::supported_repo(&row, "repo")?.is_some_and(|rid| filter.contains(&rid))
        {
            return Ok(None);
        }
        Ok(announcement(Ok(row))?.map(|(_, ann)| ann))
    }

    pub fn announcement(
        row: sql::Result<sql::Row>,
    ) -> Result<Option<(AnnouncementId, Announcement)>, Error> {
        let mut row = row?;
        let id = row.try_read::<i64, _>("rowid")? as AnnouncementId;
        let node = row.try_read::<NodeId, _>("node")?;
        let gt = row.try_read::<GossipType, _>("type")?;
        let message = match gt {
            GossipType::Refs => {
                let mut bytes = row.try_read::<&[u8], _>("message")?;
                match RefsAnnouncement::decode(&mut bytes) {
                    Ok(ann) => AnnouncementMessage::Refs(ann),
                    #[cfg(not(feature = "unstable-sha256"))]
                    Err(wire::Error::Invalid(wire::Invalid::UnsupportedRepoId)) => return Ok(None),
                    Err(err) => return Err(sql::Error::from(err).into()),
                }
            }
            GossipType::Inventory => {
                let ann = row.try_read::<InventoryAnnouncement, _>("message")?;
                AnnouncementMessage::Inventory(ann)
            }
            GossipType::Node => {
                let ann = row.try_read::<NodeAnnouncement, _>("message")?;
                AnnouncementMessage::Node(ann)
            }
        };

        let signature = match row.take("signature") {
            sql::Value::Binary(bytes) => {
                Signature::try_from(bytes.as_slice()).map_err(|source| sql::Error {
                    code: None,
                    message: Some(format!("invalid signature: {source}")),
                })?
            }
            value @ (sql::Value::Float(_)
            | sql::Value::Integer(_)
            | sql::Value::String(_)
            | sql::Value::Null) => {
                return Err(sql::Error {
                    code: None,
                    message: Some(format!(
                        "invalid value of type '{:?}' for row signature",
                        value.kind()
                    )),
                })?;
            }
        };

        let timestamp = row.try_read::<Timestamp, _>("timestamp")?;

        debug_assert_eq!(timestamp, message.timestamp());

        Ok(Some((
            id,
            Announcement {
                node,
                message,
                signature,
            },
        )))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod test {
    use super::*;
    use crate::bounded::BoundedVec;
    use localtime::LocalTime;
    use radicle::assert_matches;
    use radicle::crypto::SigningKey;
    use radicle::identity::RepoId;
    use radicle::test::arbitrary;

    #[test]
    fn pending_inventory_tracks_latest_message() {
        let mut db = Database::memory().unwrap();
        let key = SigningKey::mock(99);
        for n in [1, 2] {
            let inv = AnnouncementMessage::Inventory(crate::service::gossip::inventory(
                Timestamp::EPOCH + n,
                [],
            ))
            .signed(&key);
            db.announced(&inv.node, &inv).unwrap().unwrap();
            let pending = db
                .prepare("SELECT sha256_pending FROM announcements")
                .unwrap()
                .into_iter()
                .next()
                .unwrap()
                .unwrap()
                .read::<i64, _>(0);
            assert_eq!(pending, i64::from(!cfg!(feature = "unstable-sha256")));
            db.execute("UPDATE announcements SET sha256_pending = 1 - sha256_pending")
                .unwrap();
        }
    }

    #[cfg(feature = "unstable-sha256")]
    #[test]
    fn reconcile_cached_inventory_once() {
        use radicle::git::Oid;
        use radicle::node::routing::Store as _;
        use radicle::node::{Alias, Features, UserAgent};

        let key = SigningKey::mock(99);
        let local = arbitrary::r#gen::<NodeId>(1);
        let sha1 = RepoId::from(Oid::ZERO_SHA1);
        let added = RepoId::from(Oid::Sha256([1; 32]));
        let removed = RepoId::from(Oid::Sha256([2; 32]));
        let newer = RepoId::from(Oid::Sha256([3; 32]));
        let timestamp = Timestamp::EPOCH + 10;
        let inv =
            AnnouncementMessage::Inventory(crate::service::gossip::inventory(timestamp, [added]))
                .signed(&key);
        let peer = inv.node;
        let mut db = Database::memory()
            .unwrap()
            .init(
                &peer,
                Features::default(),
                &Alias::new("alice"),
                &UserAgent::default(),
                timestamp,
                [],
            )
            .unwrap();
        db.add_inventory([&sha1, &removed], peer, timestamp - 1)
            .unwrap();
        db.add_inventory([&newer], peer, timestamp + 1).unwrap();
        db.announced(&peer, &inv).unwrap();
        db.execute("UPDATE announcements SET sha256_pending = 1")
            .unwrap();

        db.reconcile_sha256(&local).unwrap();
        assert_eq!(db.entry(&added, &peer).unwrap(), Some(timestamp));
        assert_eq!(db.entry(&removed, &peer).unwrap(), None);
        assert_eq!(db.entry(&newer, &peer).unwrap(), Some(timestamp + 1));
        assert_eq!(db.entry(&sha1, &peer).unwrap(), Some(timestamp - 1));
        // Pruned routes must not be restored on every startup.
        db.remove_inventory(&added, &peer).unwrap();
        db.reconcile_sha256(&local).unwrap();
        assert_eq!(db.entry(&added, &peer).unwrap(), None);
    }

    #[test]
    fn mixed_gossip_history() {
        let mut db = Database::memory().unwrap();
        let key = SigningKey::mock(100);
        let timestamp = Timestamp::EPOCH;
        let refs = AnnouncementMessage::Refs(RefsAnnouncement {
            rid: radicle::git::Oid::ZERO_SHA1.into(),
            refs: BoundedVec::new(),
            timestamp,
        })
        .signed(&key);
        let nid = refs.node;
        let id = db.announced(&nid, &refs).unwrap().unwrap();
        let mut bytes = Vec::new();
        [1u8; 32].as_slice().encode(&mut bytes);
        0u16.encode(&mut bytes);
        timestamp.encode(&mut bytes);
        let mut stmt = db
            .prepare("UPDATE announcements SET message = ? WHERE rowid = ?")
            .unwrap();
        stmt.bind((1, bytes.as_slice())).unwrap();
        stmt.bind((2, id as i64)).unwrap();
        stmt.next().unwrap();
        drop(stmt);

        let inv = AnnouncementMessage::Inventory(crate::service::gossip::inventory(timestamp, []))
            .signed(&key);
        let inv_id = db.announced(&nid, &inv).unwrap().unwrap();
        db.set_relay(id, RelayStatus::Relay).unwrap();
        db.set_relay(inv_id, RelayStatus::Relay).unwrap();
        let messages = db.relays(timestamp).unwrap();
        assert_eq!(
            messages.len(),
            if cfg!(feature = "unstable-sha256") {
                2
            } else {
                1
            }
        );
        assert!(messages.contains(&(inv_id, inv.clone())));
        let history = db
            .filtered(&Filter::empty(), timestamp, Timestamp::MAX)
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(history, vec![inv]);
    }

    #[test]
    fn replay_resumes_after_filtered_rows_with_identical_sort_keys() {
        let mut db = Database::memory().unwrap();
        let key = SigningKey::mock(100);
        let count = REPLAY_BATCH_SIZE + 1;
        let mut expected = Vec::new();
        for rid in arbitrary::set::<RepoId>(count..=count) {
            let ann = AnnouncementMessage::Refs(RefsAnnouncement {
                rid,
                refs: BoundedVec::new(),
                timestamp: Timestamp::MIN,
            })
            .signed(&key);
            db.announced(&ann.node, &ann).unwrap();
            expected.push(ann);
        }
        let first = db
            .page(
                &Filter::empty(),
                Cursor::new(Timestamp::MIN),
                Timestamp::MAX,
            )
            .unwrap();
        assert!(first.entries.is_empty());
        let next = db
            .page(&Filter::default(), first.next.unwrap(), Timestamp::MAX)
            .unwrap();
        assert!(next.next.is_none());
        assert_eq!(next.entries.len(), 1);
        assert_eq!(
            next.entries.first().unwrap().as_ref().unwrap(),
            expected.last().unwrap()
        );
    }

    #[test]
    fn filter_before_decoding_refs() {
        let mut db = Database::memory().unwrap();
        let rid = arbitrary::r#gen::<RepoId>(1);
        let ann = AnnouncementMessage::Refs(RefsAnnouncement {
            rid,
            refs: BoundedVec::new(),
            timestamp: LocalTime::now().into(),
        })
        .signed(&SigningKey::mock(100));
        db.announced(&ann.node, &ann).unwrap();
        db.execute("UPDATE announcements SET message = X''")
            .unwrap();

        let first = |filter: &Filter| {
            db.filtered(filter, Timestamp::MIN, Timestamp::MAX)
                .unwrap()
                .next()
        };
        assert!(first(&Filter::empty()).is_none());
        assert!(matches!(first(&Filter::new([rid])), Some(Err(_))));
    }

    #[test]
    fn announced() {
        let mut db = Database::memory().unwrap();
        let nid = arbitrary::r#gen::<NodeId>(1);
        let rid = arbitrary::r#gen::<RepoId>(1);
        let timestamp = LocalTime::now().into();
        let secret_key = SigningKey::mock(100);
        let refs = AnnouncementMessage::Refs(RefsAnnouncement {
            rid,
            refs: BoundedVec::new(),
            timestamp,
        })
        .signed(&secret_key);
        let inv = AnnouncementMessage::Inventory(InventoryAnnouncement {
            inventory: BoundedVec::new().into(),
            timestamp,
        })
        .signed(&secret_key);

        // Only the first announcement of each type is recognized as new.
        let id1 = db.announced(&nid, &refs).unwrap().unwrap();
        assert!(db.announced(&nid, &refs).unwrap().is_none());

        let id2 = db.announced(&nid, &inv).unwrap().unwrap();
        assert!(db.announced(&nid, &inv).unwrap().is_none());

        // Nothing was set to be relayed.
        assert_eq!(db.relays(LocalTime::now().into()).unwrap().len(), 0);

        // Set the messages to be relayed.
        db.set_relay(id1, RelayStatus::Relay).unwrap();
        db.set_relay(id2, RelayStatus::Relay).unwrap();

        // Now they are returned.
        assert_matches!(
            db.relays(LocalTime::now().into()).unwrap().as_slice(),
            &[(id1_, _), (id2_, _)]
            if id1_ == id1 && id2_ == id2
        );
        // But only once.
        assert_matches!(db.relays(LocalTime::now().into()).unwrap().as_slice(), &[]);
    }
}
