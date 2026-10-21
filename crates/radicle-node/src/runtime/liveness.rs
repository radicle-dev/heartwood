use std::net::Ipv4Addr;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

use protocol::service::Message;
use protocol::service::message::{Ping, ZeroBytes};
use radicle::node::{Alias, Config, Handle as _};
use test_log::test;

use super::*;
use crate::test::node::Node;

/// A runtime running on its own thread, without the shutdown-on-drop of
/// [`crate::test::node::NodeHandle`], so that tests can observe a hang.
struct Spawned {
    id: NodeId,
    addr: net::SocketAddr,
    handle: Handle,
    signals: mpsc::std::SyncSender<Signal>,
    thread: thread::JoinHandle<Result<(), Error>>,
}

impl Spawned {
    fn new(base: &Path, alias: &str, seed: usize) -> Self {
        let node = Node::init(base, Config::test(Alias::new(alias)), seed);
        let (signals, receiver) = mpsc::std::sync_channel(1);
        let rt = Runtime::init(
            node.home.clone(),
            node.config,
            node.home.socket_default(),
            vec![(Ipv4Addr::LOCALHOST, 0).into()],
            receiver,
            node.secret_key,
        )
        .unwrap();
        let handle = rt.handle.clone();
        let thread = thread::spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(rt.run())
        });
        let addr = loop {
            if let Some(addr) = handle.listen_addrs().unwrap().into_iter().next() {
                break addr;
            }
            thread::sleep(Duration::from_millis(10));
        };

        Self {
            id: node.id,
            addr,
            handle,
            signals,
            thread,
        }
    }

    /// Wait for the runtime thread to exit, and return whether it did.
    fn exits_within(&self, timeout: Duration) -> bool {
        let start = Instant::now();
        while start.elapsed() < timeout {
            if self.thread.is_finished() {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }
}

#[test]
fn slow_gossip_peer_does_not_block_runtime() {
    let tmp = tempfile::tempdir().unwrap();
    let alice = Spawned::new(tmp.path(), "alice", 13);

    // Connect a raw gossip peer that asks for many large pongs, and never
    // reads them. Keep the endpoint and streams alive until the end.
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let _peer = rt.block_on(async {
        let endpoint = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .secret_key(iroh::SecretKey::from(SigningKey::mock(37).as_bytes()))
            .bind()
            .await
            .unwrap();
        let id = iroh::PublicKey::from_bytes(std::borrow::Borrow::borrow(&alice.id)).unwrap();
        let addr = iroh::EndpointAddr::new(id).with_ip_addr(alice.addr);
        let connection = endpoint.connect(addr, ALPN_GOSSIP).await.unwrap();
        let (mut send, recv) = connection.open_bi().await.unwrap();
        let ping = Message::Ping(Ping {
            ponglen: Ping::MAX_PONG_ZEROES,
            zeroes: ZeroBytes::new(0),
        });
        // About 16 MiB of pongs: more than the QUIC stream window plus the
        // 32 batches the peer's write channel holds. Alice may disconnect
        // the peer before all pings are written.
        for _ in 0..256 {
            if crate::wire::write_message(&mut send, &ping).await.is_err() {
                break;
            }
        }
        (endpoint, connection, send, recv)
    });

    // Let alice answer the pings until her writes to the peer block.
    thread::sleep(Duration::from_secs(3));

    // Shutdown goes through the runtime loop, so it only completes if the
    // loop is not stuck on the slow peer.
    alice.handle.clone().shutdown().unwrap();
    assert!(
        alice.exits_within(Duration::from_secs(10)),
        "runtime did not shut down while a gossip peer was not reading"
    );
}
