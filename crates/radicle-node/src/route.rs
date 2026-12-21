//! Destination-specific route selection for outbound TCP connections.
use std::io;
use std::net::SocketAddr;

/// A failed lookup is inconclusive unless the OS specifically reports that
/// the network, address family or local source address is unavailable.
pub(crate) fn available(addr: SocketAddr) -> bool {
    #[cfg(target_os = "linux")]
    match netlink_route(addr) {
        Ok(available) => return available,
        Err(err) => {
            log::debug!(target: "wire", "Netlink lookup for {addr} failed, trying UDP: {err}");
        }
    }

    match udp_route(addr) {
        Ok(()) => true,
        Err(err) if radicle::node::address::network_unavailable(&err) => false,
        Err(err) => {
            log::debug!(target: "wire", "Cannot determine route to {addr}: {err}");
            true
        }
    }
}

/// A negative route reply is conclusive. Only errors querying Netlink
/// should cause a fallback, since UDP and TCP routes can differ.
#[cfg(target_os = "linux")]
fn netlink_route(addr: SocketAddr) -> io::Result<bool> {
    use rtnetlink::RouteMessageBuilder;
    use rtnetlink::packet_core::{NLM_F_REQUEST, NetlinkMessage, NetlinkPayload};
    use rtnetlink::packet_route::{RouteNetlinkMessage, route::RouteType};
    use rtnetlink::sys::{self, Socket, protocols::NETLINK_ROUTE};

    // Ask for the kernel's route to one TCP endpoint, including policy
    // routing rules. A fresh socket isolates the reply from other requests.
    let route = RouteMessageBuilder::<std::net::IpAddr>::new()
        .destination_prefix(addr.ip(), if addr.is_ipv4() { 32 } else { 128 })
        .map_err(io::Error::other)?
        .ip_protocol(libc::IPPROTO_TCP as u8)
        .dport(addr.port())
        .build();
    let mut request = NetlinkMessage::from(RouteNetlinkMessage::GetRoute(route));
    request.header.flags = NLM_F_REQUEST;
    request.finalize();
    let mut buf = vec![0; request.buffer_len()];
    request.serialize(&mut buf);

    let socket = Socket::new(NETLINK_ROUTE)?;
    // RTM_GETROUTE normally replies synchronously. Never block the reactor
    // if the reply is delayed or lost.
    socket.set_non_blocking(true)?;
    socket.send_to(&buf, &sys::SocketAddr::new(0, 0), 0)?;
    let (reply, sender) = socket.recv_from_full()?;
    if sender.port_number() != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let reply =
        NetlinkMessage::<RouteNetlinkMessage>::deserialize(&reply).map_err(io::Error::other)?;
    if let NetlinkPayload::Error(err) = reply.payload {
        let err = err.to_io();
        if radicle::node::address::network_unavailable(&err) {
            return Ok(false);
        }
        return Err(err);
    }
    let NetlinkPayload::InnerMessage(RouteNetlinkMessage::NewRoute(route)) = reply.payload else {
        return Err(io::ErrorKind::InvalidData.into());
    };
    Ok(!matches!(
        route.header.kind,
        RouteType::Unreachable | RouteType::BlackHole | RouteType::Prohibit
    ))
}

fn udp_route(addr: SocketAddr) -> io::Result<()> {
    use std::net::{Ipv4Addr, Ipv6Addr, UdpSocket};

    // UDP connect asks the OS to select a route without sending a datagram.
    let socket = match addr {
        SocketAddr::V4(_) => UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?,
        SocketAddr::V6(_) => UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0))?,
    };
    socket.connect(addr)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loopback_routes() {
        for addr in ["127.0.0.1:8776", "[::1]:8776"] {
            let addr: SocketAddr = addr.parse().unwrap();
            // Hosts may have either family disabled.
            if std::net::TcpListener::bind(SocketAddr::new(addr.ip(), 0)).is_ok() {
                assert!(available(addr));
                udp_route(addr).unwrap();
            }
        }
    }

    // Run with `unshare -Urn cargo test -p radicle-node --lib missing_routes -- --ignored`.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires an isolated network namespace with no external routes"]
    fn missing_routes() {
        for addr in ["192.0.2.1:8776", "[2001:db8::1]:8776"] {
            let addr = addr.parse().unwrap();
            assert!(!netlink_route(addr).unwrap());
            assert!(!available(addr));
            assert_eq!(
                udp_route(addr).unwrap_err().kind(),
                io::ErrorKind::NetworkUnreachable
            );
        }
    }
}
