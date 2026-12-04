use std::{mem, net};

use bytes::Buf;
use bytes::BufMut;
use radicle::crypto::{PublicKeyBytes, Signature};
use radicle::git::Oid;
use radicle::identity::RepoId;
use radicle::node::Address;
use radicle::node::NodeId;
use radicle::node::Timestamp;
use radicle::node::address::AddressType;

use crate::bounded::BoundedVec;
use crate::service::filter::Filter;
use crate::service::message::*;
use crate::wire;

/// Message type.
#[repr(u16)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageType {
    NodeAnnouncement = 2,
    InventoryAnnouncement = 4,
    RefsAnnouncement = 6,
    Subscribe = 8,
    Ping = 10,
    Pong = 12,
    Info = 14,
}

impl From<MessageType> for u16 {
    fn from(other: MessageType) -> Self {
        other as u16
    }
}

impl TryFrom<u16> for MessageType {
    type Error = u16;

    fn try_from(other: u16) -> Result<Self, Self::Error> {
        match other {
            2 => Ok(MessageType::NodeAnnouncement),
            4 => Ok(MessageType::InventoryAnnouncement),
            6 => Ok(MessageType::RefsAnnouncement),
            8 => Ok(MessageType::Subscribe),
            10 => Ok(MessageType::Ping),
            12 => Ok(MessageType::Pong),
            14 => Ok(MessageType::Info),
            _ => Err(other),
        }
    }
}

impl Message {
    /// The maximum supported message size in bytes.
    pub const MAX_SIZE: wire::Size =
        wire::Size::MAX - (mem::size_of::<MessageType>() as wire::Size);

    #[must_use]
    pub fn type_id(&self) -> u16 {
        match self {
            Self::Subscribe { .. } => MessageType::Subscribe,
            Self::Announcement(Announcement { message, .. }) => match message {
                AnnouncementMessage::Node(_) => MessageType::NodeAnnouncement,
                AnnouncementMessage::Inventory(_) => MessageType::InventoryAnnouncement,
                AnnouncementMessage::Refs(_) => MessageType::RefsAnnouncement,
            },
            Self::Info(_) => MessageType::Info,
            Self::Ping { .. } => MessageType::Ping,
            Self::Pong { .. } => MessageType::Pong,
        }
        .into()
    }
}

impl wire::Encode for AnnouncementMessage {
    fn encode(&self, buf: &mut impl BufMut) {
        match self {
            Self::Node(ann) => ann.encode(buf),
            Self::Inventory(ann) => ann.encode(buf),
            Self::Refs(ann) => ann.encode(buf),
        }
    }
}

impl RefsAnnouncement {
    // Message::MAX_SIZE already excludes the message type. A signed
    // announcement also carries the signer's public key and signature.
    const MAX_BODY_SIZE: usize = Message::MAX_SIZE as usize - size_of::<PublicKeyBytes>() - 64;

    /// Maximum number of remotes that can be announced for this repository.
    #[must_use]
    pub fn remote_limit(rid: RepoId) -> usize {
        let oid_size = size_of::<wire::Size>() + rid.len();
        let header_size = oid_size + size_of::<wire::Size>() + size_of::<u64>();
        let remote_size = size_of::<PublicKeyBytes>() + oid_size;
        REF_REMOTE_LIMIT.min((Self::MAX_BODY_SIZE - header_size) / remote_size)
    }
}

impl wire::Encode for RefsAnnouncement {
    fn encode(&self, buf: &mut impl BufMut) {
        self.rid.encode(buf);
        self.refs.encode(buf);
        self.timestamp.encode(buf);
    }
}

impl wire::Decode for RefsAnnouncement {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let start = buf.remaining();
        let rid = RepoId::decode(buf)?;
        let refs = BoundedVec::<_, REF_REMOTE_LIMIT>::decode(buf)?;
        let timestamp = Timestamp::decode(buf)?;
        let size = start - buf.remaining();
        if size > Self::MAX_BODY_SIZE {
            return Err(wire::Invalid::RefsAnnouncementTooLarge { size }.into());
        }

        Ok(Self {
            rid,
            refs,
            timestamp,
        })
    }
}

impl wire::Encode for InventoryEntry {
    fn encode(&self, buf: &mut impl BufMut) {
        match self {
            Self::Repository(id) => id.encode(buf),
            #[cfg(not(feature = "unstable-sha256"))]
            Self::Sha256(bytes) => bytes.as_slice().encode(buf),
        }
    }
}

impl wire::Decode for InventoryEntry {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let len = wire::Size::decode(buf)? as usize;
        #[cfg(not(feature = "unstable-sha256"))]
        if len == 32 {
            return Ok(Self::Sha256(wire::Decode::decode(buf)?));
        }
        Ok(Self::Repository(wire::decode_oid(buf, len)?.into()))
    }
}

impl wire::Encode for InventoryAnnouncement {
    fn encode(&self, buf: &mut impl BufMut) {
        self.inventory.0.encode(buf);
        self.timestamp.encode(buf);
    }
}

impl wire::Decode for InventoryAnnouncement {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let start = buf.remaining();
        let inventory = Inventory(BoundedVec::decode(buf)?);
        let size = start - buf.remaining() - mem::size_of::<wire::Size>();
        if size > INVENTORY_LIMIT_BYTES {
            return Err(wire::Invalid::InventoryTooLarge { size }.into());
        }
        let timestamp = Timestamp::decode(buf)?;

        Ok(Self {
            inventory,
            timestamp,
        })
    }
}

/// The type tracking the different variants of [`Info`] for encoding and
/// decoding purposes.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfoType {
    RefsAlreadySynced = 1,
}

impl From<InfoType> for u16 {
    fn from(other: InfoType) -> Self {
        other as u16
    }
}

impl TryFrom<u16> for InfoType {
    type Error = u16;

    fn try_from(other: u16) -> Result<Self, Self::Error> {
        match other {
            1 => Ok(Self::RefsAlreadySynced),
            n => Err(n),
        }
    }
}

impl From<Info> for InfoType {
    fn from(info: Info) -> Self {
        (&info).into()
    }
}

impl From<&Info> for InfoType {
    fn from(info: &Info) -> Self {
        match info {
            Info::RefsAlreadySynced { .. } => Self::RefsAlreadySynced,
        }
    }
}

impl wire::Encode for Info {
    fn encode(&self, buf: &mut impl BufMut) {
        u16::from(InfoType::from(self)).encode(buf);
        match self {
            Info::RefsAlreadySynced { rid, at } => {
                rid.encode(buf);
                at.encode(buf);
            }
        }
    }
}

impl wire::Decode for Info {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let info_type = buf.try_get_u16()?;

        match InfoType::try_from(info_type) {
            Ok(InfoType::RefsAlreadySynced) => {
                let rid = RepoId::decode(buf)?;
                let at = Oid::decode(buf)?;

                Ok(Self::RefsAlreadySynced { rid, at })
            }
            Err(other) => Err(wire::Invalid::InfoMessageType { actual: other }.into()),
        }
    }
}

impl wire::Encode for Message {
    fn encode(&self, buf: &mut impl BufMut) {
        let buf = &mut buf.limit(wire::Size::MAX as usize);

        self.type_id().encode(buf);

        match self {
            Self::Subscribe(Subscribe {
                filter,
                since,
                until,
            }) => {
                filter.encode(buf);
                since.encode(buf);
                until.encode(buf);
            }
            Self::Announcement(Announcement {
                node,
                message,
                signature,
            }) => {
                node.encode(buf);
                signature.encode(buf);
                message.encode(buf);
            }
            Self::Info(info) => {
                info.encode(buf);
            }
            Self::Ping(Ping { ponglen, zeroes }) => {
                ponglen.encode(buf);
                zeroes.encode(buf);
            }
            Self::Pong { zeroes } => {
                zeroes.encode(buf);
            }
        }
    }
}

impl wire::Decode for Message {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let type_id = buf.try_get_u16()?;

        match MessageType::try_from(type_id) {
            Ok(MessageType::Subscribe) => {
                let filter = Filter::decode(buf)?;
                let since = Timestamp::decode(buf)?;
                let until = Timestamp::decode(buf)?;

                Ok(Self::Subscribe(Subscribe {
                    filter,
                    since,
                    until,
                }))
            }
            Ok(MessageType::NodeAnnouncement) => {
                let node = NodeId::decode(buf)?;
                let signature = Signature::decode(buf)?;
                let message = NodeAnnouncement::decode(buf)?.into();

                Ok(Announcement {
                    node,
                    message,
                    signature,
                }
                .into())
            }
            Ok(MessageType::InventoryAnnouncement) => {
                let node = NodeId::decode(buf)?;
                let signature = Signature::decode(buf)?;
                let message = InventoryAnnouncement::decode(buf)?.into();

                Ok(Announcement {
                    node,
                    message,
                    signature,
                }
                .into())
            }
            Ok(MessageType::RefsAnnouncement) => {
                let node = NodeId::decode(buf)?;
                let signature = Signature::decode(buf)?;
                let message = RefsAnnouncement::decode(buf)?.into();

                Ok(Announcement {
                    node,
                    message,
                    signature,
                }
                .into())
            }
            Ok(MessageType::Info) => {
                let info = Info::decode(buf)?;
                Ok(Self::Info(info))
            }
            Ok(MessageType::Ping) => {
                let ponglen = u16::decode(buf)?;
                let zeroes = ZeroBytes::decode(buf)?;
                Ok(Self::Ping(Ping { ponglen, zeroes }))
            }
            Ok(MessageType::Pong) => {
                let zeroes = ZeroBytes::decode(buf)?;
                Ok(Self::Pong { zeroes })
            }
            Err(other) => Err(wire::Invalid::MessageType { actual: other }.into()),
        }
    }
}

impl wire::Encode for Address {
    fn encode(&self, buf: &mut impl BufMut) {
        match self {
            Self::Ipv4 { host, port } => {
                u8::from(AddressType::Ipv4).encode(buf);
                host.octets().encode(buf);
                port.encode(buf);
            }
            Self::Ipv6 { host, port, .. } => {
                u8::from(AddressType::Ipv6).encode(buf);
                host.octets().encode(buf);
                port.encode(buf);
            }
            Self::Dns { host, port } => {
                u8::from(AddressType::Dns).encode(buf);
                host.encode(buf);
                port.encode(buf);
            }
            #[cfg(feature = "tor")]
            Self::Tor { host, port } => {
                u8::from(AddressType::Onion).encode(buf);
                let bytes: &[u8; 32] = host.as_ref();
                bytes.encode(buf);
                port.encode(buf);
            }
            #[cfg(feature = "i2p")]
            Self::I2p { host, port } => {
                u8::from(AddressType::I2p).encode(buf);
                host.encode(buf);
                port.encode(buf);
            }
            Self::Iroh => {
                u8::from(AddressType::Iroh).encode(buf);
            }
        }
    }
}

impl wire::Decode for Address {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        match AddressType::try_from(buf.try_get_u8()?) {
            Ok(AddressType::Ipv4) => {
                let octets: [u8; 4] = wire::Decode::decode(buf)?;
                let host = net::Ipv4Addr::from(octets);
                let port = u16::decode(buf)?;
                Ok(Self::Ipv4 { host, port })
            }
            Ok(AddressType::Ipv6) => {
                let octets: [u8; 16] = wire::Decode::decode(buf)?;
                let host = net::Ipv6Addr::from(octets);
                let port = u16::decode(buf)?;
                Ok(Self::Ipv6 {
                    host,
                    port,
                    without_square_brackets: false,
                })
            }
            Ok(AddressType::Dns) => {
                let host: String = wire::Decode::decode(buf)?;
                let port = u16::decode(buf)?;
                Ok(Self::Dns { host, port })
            }
            #[cfg(feature = "tor")]
            Ok(AddressType::Onion) => {
                let host: [u8; 32] = wire::Decode::decode(buf)?;
                let port = u16::decode(buf)?;
                Ok(Self::Tor {
                    host: host.into(),
                    port,
                })
            }
            #[cfg(feature = "i2p")]
            Ok(AddressType::I2p) => {
                let host = wire::Decode::decode(buf)?;
                let port = u16::decode(buf)?;
                Ok(Self::I2p { host, port })
            }
            Ok(AddressType::Iroh) => Ok(Self::Iroh),
            Ok(other) => {
                return Err(wire::Invalid::AddressType {
                    actual: other.into(),
                }
                .into());
            }
            Err(other) => return Err(wire::Invalid::AddressType { actual: other }.into()),
        }
    }
}

impl wire::Encode for ZeroBytes {
    fn encode(&self, buf: &mut impl BufMut) {
        (self.len() as u16).encode(buf);
        buf.put_bytes(0u8, self.len());
    }
}

impl wire::Decode for ZeroBytes {
    fn decode(buf: &mut impl Buf) -> Result<Self, wire::Error> {
        let zeroes = u16::decode(buf)?;
        for _ in 0..zeroes {
            _ = u8::decode(buf)?;
        }
        Ok(ZeroBytes::new(zeroes))
    }
}

#[cfg(test)]
mod tests {
    use qcheck_macros::quickcheck;
    use radicle::node::UserAgent;
    use radicle::test::arbitrary;

    use crate::deserializer::Deserializer;
    use crate::prop_roundtrip;
    use crate::wire::{Encode as _, roundtrip};

    use super::*;

    prop_roundtrip!(Address);
    prop_roundtrip!(Message);

    #[test]
    #[cfg(feature = "unstable-sha256")]
    fn oversized_refs_announcement_is_rejected() {
        let at = Oid::ZERO_SHA256;
        let rid = RepoId::from(at);
        let tip = radicle::storage::refs::RefsAt {
            remote: arbitrary::r#gen(1),
            at,
        };
        let ann = RefsAnnouncement {
            rid,
            refs: vec![tip; RefsAnnouncement::remote_limit(rid) + 1]
                .try_into()
                .unwrap(),
            timestamp: arbitrary::r#gen(1),
        };
        let body = ann.encode_to_vec();
        assert!(matches!(
            <RefsAnnouncement as wire::Decode>::decode_exact(&body),
            Err(wire::Invalid::RefsAnnouncementTooLarge { size }) if size == body.len()
        ));
    }

    #[test]
    fn signed_mixed_inventory() {
        use wire::Decode as _;

        let mut bytes = Vec::new();
        3u16.encode(&mut bytes);
        Oid::Sha1([1; 20]).encode(&mut bytes);
        [2u8; 32].as_slice().encode(&mut bytes);
        Oid::Sha1([3; 20]).encode(&mut bytes);
        Timestamp::EPOCH.encode(&mut bytes);

        let inventory = InventoryAnnouncement::decode_exact(&bytes).unwrap();
        assert_eq!(inventory.encode_to_vec(), bytes);
        let ids = inventory.inventory.iter().copied().collect::<Vec<_>>();
        let expected = vec![
            RepoId::from(Oid::Sha1([1; 20])),
            #[cfg(feature = "unstable-sha256")]
            RepoId::from(Oid::Sha256([2; 32])),
            RepoId::from(Oid::Sha1([3; 20])),
        ];
        assert_eq!(ids, expected);
        let signer = radicle::crypto::SigningKey::mock(147);
        let msg = Message::inventory(inventory, &signer);
        let Message::Announcement(ann) = Message::decode_exact(&msg.encode_to_vec()).unwrap()
        else {
            panic!("expected announcement");
        };
        assert!(ann.verify());
    }

    #[test]
    fn inventory_rejects_invalid_lengths() {
        use wire::Decode as _;

        let mut bytes = Vec::new();
        1u16.encode(&mut bytes);
        [0u8; 21].as_slice().encode(&mut bytes);
        Timestamp::EPOCH.encode(&mut bytes);
        assert!(matches!(
            InventoryAnnouncement::decode_exact(&bytes),
            Err(wire::Invalid::Oid { actual: 21 })
        ));

        let mut bytes = Vec::new();
        1924u16.encode(&mut bytes);
        for _ in 0..1924 {
            [0u8; 32].as_slice().encode(&mut bytes);
        }
        Timestamp::EPOCH.encode(&mut bytes);
        assert!(matches!(
            InventoryAnnouncement::decode_exact(&bytes),
            Err(wire::Invalid::InventoryTooLarge { .. })
        ));
    }

    #[test]
    fn inv_ann_max_size() {
        let signer = radicle::crypto::SigningKey::mock(147);
        let mut inv: [RepoId; INVENTORY_LIMIT_SHA1] = [Oid::ZERO_SHA1.into(); INVENTORY_LIMIT_SHA1];

        for item in inv.iter_mut() {
            loop {
                *item = arbitrary::r#gen(1);
                if item.object_format() == radicle::git::ObjectFormat::Sha1 {
                    break;
                }
            }
        }

        let ann = AnnouncementMessage::Inventory(InventoryAnnouncement {
            inventory: BoundedVec::collect_from(&mut inv.into_iter()).into(),
            timestamp: arbitrary::r#gen(1),
        });
        let ann = ann.signed(&signer);
        let msg = Message::Announcement(ann);
        let data = msg.encode_to_vec();

        assert!(data.len() < wire::Size::MAX as usize);
    }

    #[test]
    fn node_ann_max_size() {
        let signer = radicle::crypto::SigningKey::mock(247);
        let addrs: [Address; ADDRESS_LIMIT] = arbitrary::r#gen(1);
        let alias = ['@'; radicle::node::MAX_ALIAS_LENGTH];
        let ann = AnnouncementMessage::Node(NodeAnnouncement {
            version: 1,
            features: Default::default(),
            alias: radicle::node::Alias::new(String::from_iter(alias)),
            addresses: BoundedVec::collect_from(&mut addrs.into_iter()),
            timestamp: arbitrary::r#gen(1),
            nonce: u64::MAX,
            agent: UserAgent::default(),
        });
        let ann = ann.signed(&signer);
        let msg = Message::Announcement(ann);
        let data = msg.encode_to_vec();

        assert!(data.len() < wire::Size::MAX as usize);
    }

    #[test]
    fn pingpong_encode_max_size() {
        Message::Ping(Ping {
            ponglen: 0,
            zeroes: ZeroBytes::new(Ping::MAX_PING_ZEROES),
        })
        .encode_to_vec();

        (Message::Pong {
            zeroes: ZeroBytes::new(Ping::MAX_PONG_ZEROES),
        })
        .encode_to_vec();
    }

    #[test]
    #[should_panic(expected = "advance out of bounds")]
    fn ping_encode_size_overflow() {
        Message::Ping(Ping {
            ponglen: 0,
            zeroes: ZeroBytes::new(Ping::MAX_PING_ZEROES + 1),
        })
        .encode_to_vec();
    }

    #[test]
    #[should_panic(expected = "advance out of bounds")]
    fn pong_encode_size_overflow() {
        Message::Pong {
            zeroes: ZeroBytes::new(Ping::MAX_PONG_ZEROES + 1),
        }
        .encode_to_vec();
    }

    #[test]
    fn prop_message_decoder() {
        fn property(items: Vec<Message>) {
            let mut decoder = Deserializer::<1048576, Message>::new(8);

            for item in &items {
                item.encode(&mut decoder);
            }
            for item in items {
                assert_eq!(decoder.next().unwrap().unwrap(), item);
            }
        }

        qcheck::QuickCheck::new()
            .r#gen(qcheck::Gen::new(16))
            .quickcheck(property as fn(items: Vec<Message>));
    }

    #[quickcheck]
    fn prop_zero_bytes_encode_decode(zeroes: wire::Size) -> qcheck::TestResult {
        if zeroes > Ping::MAX_PING_ZEROES {
            return qcheck::TestResult::discard();
        }

        roundtrip(ZeroBytes::new(zeroes));

        qcheck::TestResult::passed()
    }
}
