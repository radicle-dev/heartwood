pub(crate) mod presets {
    use std::borrow::Cow;
    use std::collections::BTreeSet;
    use std::net;

    use iroh::address_lookup::{AddrFilter, PkarrPublisher, PkarrResolver};
    use iroh::endpoint::presets::Minimal;
    use iroh::{RelayMode, RelayUrl, TransportAddr};
    use radicle::node::config::Lookup;
    use url::Url;

    pub(crate) struct Radicle {
        /// The addresses the node is configured to be reachable at.
        external: BTreeSet<net::SocketAddr>,
        /// How lookup on the local network is used.
        #[cfg_attr(not(feature = "iroh-mdns-address-lookup"), allow(dead_code))]
        mdns: Lookup,
    }

    impl Radicle {
        const DOMAIN: &str = "iroh.radicle.network";

        pub(crate) fn new(
            external: impl IntoIterator<Item = net::SocketAddr>,
            mdns: Lookup,
        ) -> Self {
            Self {
                external: external.into_iter().collect(),
                mdns,
            }
        }

        /// The addresses to publish for lookup by Node ID: relays, and the
        /// addresses the node is configured to be reachable at. Other
        /// addresses, such as those of local interfaces, are not published.
        fn published(&self) -> AddrFilter {
            let external = self.external.clone();

            AddrFilter::new(move |addrs| {
                Cow::Owned(
                    addrs
                        .iter()
                        .filter(|addr| match addr {
                            TransportAddr::Relay(_) => true,
                            TransportAddr::Ip(addr) => external.contains(addr),
                            _ => false,
                        })
                        .cloned()
                        .collect(),
                )
            })
        }

        fn https(instance: usize, region: &str, service: &str, path: &str) -> Url {
            format!(
                "https://{instance}.{region}.{service}.{}{path}",
                Self::DOMAIN
            )
            .parse()
            .expect("valid URL")
        }

        /// Produces a [`RelayUrl`] for the given instance and region.
        fn relay(instance: usize, region: &str) -> RelayUrl {
            let url = Radicle::https(instance, region, "relay", "/");
            RelayUrl::from(url)
        }

        /// Produces a [`Url`] for the given instance and region for the DNS service.
        fn pkarr(instance: usize, region: &str) -> Url {
            Radicle::https(instance, region, "dns", "/pkarr")
        }
    }

    impl iroh::endpoint::presets::Preset for Radicle {
        fn apply(self, mut builder: iroh::endpoint::Builder) -> iroh::endpoint::Builder {
            builder = Minimal.apply(builder);

            // Set up relays.
            {
                let relays: [RelayUrl; 2] = [Radicle::relay(1, "eu"), Radicle::relay(1, "us")];

                builder = builder.relay_mode(RelayMode::Custom(iroh::RelayMap::from_iter(relays)));
            }

            // Set up Pkarr.
            {
                let pkarr: [Url; 2] = [Radicle::pkarr(1, "eu"), Radicle::pkarr(1, "us")];

                builder = iroh::endpoint::presets::Minimal.apply(builder);

                let publish_eu =
                    PkarrPublisher::builder(pkarr[0].clone()).addr_filter(self.published());
                let publish_us =
                    PkarrPublisher::builder(pkarr[1].clone()).addr_filter(self.published());

                let resolve_eu = PkarrResolver::builder(pkarr[0].clone());
                let resolve_us = PkarrResolver::builder(pkarr[1].clone());

                builder = builder.address_lookup(publish_eu);
                builder = builder.address_lookup(publish_us);
                builder = builder.address_lookup(resolve_eu);
                builder = builder.address_lookup(resolve_us);
            }

            // Set up mDNS.
            #[cfg(feature = "iroh-mdns-address-lookup")]
            if self.mdns != Lookup::Off {
                let mdns = iroh_mdns_address_lookup::MdnsAddressLookup::builder()
                    .service_name("radicle-node")
                    .advertise(self.mdns == Lookup::Full);

                builder = builder.address_lookup(mdns);

                // TODO: Consider filtering addresses via `builder.addr_filter(…)`.
            }

            #[cfg(feature = "iroh-mainline-address-lookup")]
            {
                let mainline = iroh_mainline_address_lookup::DhtAddressLookup::builder()
                    .addr_filter(self.published());

                builder = builder.address_lookup(mainline);
            }

            builder
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod test {
        use super::*;

        #[test]
        fn test_published_addresses() {
            let relay = TransportAddr::Relay("https://relay.example/".parse().unwrap());
            let external = TransportAddr::Ip(([203, 0, 113, 7], 8776).into());
            let local = TransportAddr::Ip(([192, 168, 1, 7], 8776).into());
            let addrs = vec![relay.clone(), external.clone(), local.clone()];

            let seed = Radicle::new([([203, 0, 113, 7], 8776).into()], Lookup::Full);
            assert_eq!(
                seed.published().apply(&addrs).into_owned(),
                vec![relay.clone(), external]
            );

            let home = Radicle::new([], Lookup::Full);
            assert_eq!(home.published().apply(&addrs).into_owned(), vec![relay]);
        }
    }
}

pub(crate) mod address_discovery {
    use std::collections::HashMap;
    use std::net;
    use std::sync::{Arc, Mutex, PoisonError, mpsc};

    use iroh::EndpointAddr;
    use iroh::address_lookup::memory::MemoryLookup;
    use radicle::node::address::Store as _;
    use radicle::node::events::Emitter;
    use radicle::node::{Address, Event, NodeId};

    /// Makes addresses learned by the Radicle node available to iroh.
    pub(crate) struct AddressDiscovery {
        candidates: Candidates,
        events: mpsc::Receiver<Event>,
    }

    impl AddressDiscovery {
        /// Initialize the candidates from the address book, falling back to the
        /// network's bootstrap nodes when the book contains no addresses.
        pub(crate) async fn new(
            db: &radicle::node::Database,
            network: radicle::node::config::Network,
            emitter: &Emitter<Event>,
        ) -> Result<Self, radicle::node::address::Error> {
            // Subscribe before reading the database so that announcements
            // emitted while initialization is in progress aren't missed.
            let events = emitter.subscribe();
            let candidates = Candidates::new();
            let mut addresses = HashMap::<NodeId, Vec<Address>>::new();

            let mut empty = true;
            for entry in db.entries()? {
                empty = false;
                if entry.address.banned {
                    continue;
                }
                addresses
                    .entry(entry.node)
                    .or_default()
                    .push(entry.address.addr);
            }
            if empty {
                for (_, _, bootstrap) in network.bootstrap() {
                    for address in bootstrap {
                        let (nid, address) = address.into_pair();
                        addresses.entry(nid).or_default().push(address);
                    }
                }
            }
            for (nid, addresses) in addresses {
                candidates.add(nid, &addresses).await;
            }

            Ok(Self { candidates, events })
        }

        /// Return the candidates, to add addresses to and to register with
        /// the iroh endpoint.
        pub(crate) fn candidates(&self) -> Candidates {
            self.candidates.clone()
        }

        /// Add all node addresses waiting on the event subscription.
        pub(crate) async fn update(&self) {
            while let Ok(event) = self.events.try_recv() {
                if let Event::NodeAnnounced { nid, addresses, .. } = event {
                    self.candidates.add(nid, &addresses).await;
                }
            }
        }
    }

    /// Direct candidates for dialing endpoints by ID.
    #[derive(Clone, Default)]
    pub(crate) struct Candidates {
        lookup: MemoryLookup,
        /// Iroh selects paths by socket address. This maps a socket address
        /// back to the address it was derived from, where the two differ, as
        /// for a DNS name.
        origins: Arc<Mutex<HashMap<(NodeId, net::SocketAddr), Address>>>,
    }

    impl Candidates {
        fn new() -> Self {
            Self {
                lookup: MemoryLookup::with_provenance("radicle"),
                origins: Arc::default(),
            }
        }

        /// Return the lookup to register with the iroh endpoint.
        pub(crate) fn lookup(&self) -> MemoryLookup {
            self.lookup.clone()
        }

        /// Return the address under which a node is known to be reachable at
        /// a socket address: the address that a candidate was derived from,
        /// or `iroh`, if the socket address is not a candidate, since it
        /// was then found by looking up the node ID.
        pub(crate) fn address(&self, nid: &NodeId, addr: &net::SocketAddr) -> Address {
            let origin = self
                .origins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&(*nid, *addr))
                .cloned();

            origin.unwrap_or_else(|| {
                if self.contains(nid, addr) {
                    Address::from(*addr)
                } else {
                    Address::Iroh
                }
            })
        }

        /// Whether a socket address is a candidate for a node.
        fn contains(&self, nid: &NodeId, addr: &net::SocketAddr) -> bool {
            iroh::PublicKey::from_bytes(std::borrow::Borrow::borrow(nid))
                .ok()
                .and_then(|id| self.lookup.get_endpoint_info(id))
                .is_some_and(|info| info.ip_addrs().any(|candidate| candidate == addr))
        }

        /// Make direct candidates available before dialing an endpoint by ID.
        pub(crate) async fn add(&self, nid: NodeId, addresses: &[Address]) {
            let id = match iroh::PublicKey::from_bytes(std::borrow::Borrow::borrow(&nid)) {
                Ok(id) => id,
                Err(err) => {
                    log::warn!(target: "node", "Ignoring addresses for invalid node ID {nid}: {err}");
                    return;
                }
            };
            let mut resolved = Vec::<(net::SocketAddr, &Address)>::new();

            for address in addresses {
                if let Some(addr) = address.ip_to_socket_addr() {
                    resolved.push((addr, address));
                    continue;
                }
                match address {
                    Address::Dns { host, port } => {
                        match tokio::net::lookup_host((host.as_str(), *port)).await {
                            Ok(addrs) => resolved.extend(addrs.map(|addr| (addr, address))),
                            Err(err) => {
                                log::debug!(target: "node", "Unable to resolve direct address {host}:{port}: {err}");
                            }
                        }
                    }
                    #[cfg(feature = "tor")]
                    address @ Address::Tor { .. } => {
                        log::warn!(target: "node", "Tor transport is not yet supported. Ignoring address '{address}'.");
                    }
                    #[cfg(feature = "i2p")]
                    address @ Address::I2p { .. } => {
                        log::warn!(target: "node", "I2P transport is not yet supported. Ignoring address '{address}'.");
                    }
                    Address::Iroh => {}
                    address => {
                        log::warn!(target: "node", "Ignoring unsupported address '{address}'.");
                    }
                }
            }
            let endpoint = EndpointAddr::new(id).with_addrs(
                resolved
                    .iter()
                    .map(|(addr, _)| iroh::TransportAddr::Ip(*addr)),
            );
            let origins = resolved
                .into_iter()
                .filter(|(addr, address)| Address::from(*addr) != **address)
                .map(|(addr, address)| ((nid, addr), address.clone()))
                .collect::<Vec<_>>();

            if !origins.is_empty() {
                self.origins
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend(origins);
            }
            self.lookup.add_endpoint_info(endpoint);
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod test {
        use super::*;

        #[tokio::test]
        async fn test_address_of_candidates() {
            let nid: NodeId = "z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi"
                .parse()
                .unwrap();
            let name = Address::Dns {
                host: "localhost".to_owned(),
                port: 8776,
            };
            let ip: net::SocketAddr = ([203, 0, 113, 7], 8776).into();
            let candidates = Candidates::new();

            candidates
                .add(nid, &[name.clone(), Address::from(ip)])
                .await;

            // A name is remembered for the socket addresses it resolves to.
            let resolved: net::SocketAddr = ([127, 0, 0, 1], 8776).into();
            assert_eq!(candidates.address(&nid, &resolved), name);
            // An IP address is its own origin.
            assert_eq!(candidates.address(&nid, &ip), Address::from(ip));
            // Any other socket address was found by looking up the node ID.
            let found: net::SocketAddr = ([198, 51, 100, 5], 40123).into();
            assert_eq!(candidates.address(&nid, &found), Address::Iroh);
        }
    }
}
