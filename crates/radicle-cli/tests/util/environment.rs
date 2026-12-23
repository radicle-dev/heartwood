use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use radicle::cob::cache::COBS_DB_FILE;
use radicle::crypto::ssh::Keystore;
use radicle::crypto::{Signer as _, SigningKey};
use radicle::git;
use radicle::node;
use radicle::node::policy::store as policy;
use radicle::node::{Alias, Config, NodeId, POLICIES_DB_FILE};
use radicle::profile;
use radicle::profile::Home;
use radicle::storage::git::transport;
use radicle::{Profile, Storage};
use radicle_localtime::LocalTime;

use radicle_node::test::node::{Node, NodeHandle};

pub(crate) mod config {
    use super::*;
    use radicle::node::config::{Config, Limits, Network, RateLimit, RateLimits};

    /// Configuration for a test seed node.
    ///
    /// It sets the `RateLimit::capacity` to `usize::MAX` ensuring
    /// that there are no rate limits for test nodes, since they all
    /// operate on the same IP address. This prevents any announcement
    /// messages from being dropped.
    pub fn seed(alias: &'static str) -> Config {
        Config {
            network: Network::Test,
            relay: node::config::Relay::Always,
            limits: Limits {
                rate: RateLimits {
                    inbound: RateLimit {
                        fill_rate: 1.0,
                        capacity: usize::MAX,
                    }
                    .into(),
                    outbound: RateLimit {
                        fill_rate: 1.0,
                        capacity: usize::MAX,
                    }
                    .into(),
                },
                ..Limits::default()
            },
            external_addresses: vec![
                node::Address::from_str(&format!("{alias}.radicle.example:8776")).unwrap(),
            ],
            ..node(alias)
        }
    }

    /// Relay node config.
    pub fn relay(alias: &'static str) -> Config {
        Config {
            relay: node::config::Relay::Always,
            ..node(alias)
        }
    }

    /// Test node config.
    pub fn node(alias: &'static str) -> Config {
        Config::test(Alias::new(alias))
    }
}

/// Test environment.
pub struct Environment {
    tempdir: tempfile::TempDir,
    pub(super) users: BTreeMap<Alias, NodeId>,
    working_dirs: BTreeMap<Alias, PathBuf>,
}

impl Default for Environment {
    fn default() -> Self {
        Self::new()
    }
}

impl Environment {
    /// Create a new test environment.
    pub fn new() -> Self {
        Self {
            tempdir: tempfile::Builder::new()
                .prefix("")
                .rand_bytes(3)
                .tempdir()
                .unwrap(),
            users: BTreeMap::new(),
            working_dirs: BTreeMap::new(),
        }
    }

    /// Return the path of the temporary directory at which
    /// this testing environment is rooted.
    pub fn tempdir(&self) -> PathBuf {
        self.tempdir.path().into()
    }

    /// Return the home directory of the user with the given alias.
    /// This is in analogy to a Unix home directory.
    pub fn unix_home(&self, has_alias: &impl HasAlias) -> PathBuf {
        self.tempdir().join(has_alias.alias().to_string())
    }

    /// Return the Radicle path of the user with the given alias.
    /// This is in analogy to `$RAD_HOME` and always a subdirectory of
    /// the user's home directory (see [`Environment::unix_home`]).
    pub fn rad_home(&self, has_alias: &impl HasAlias) -> Home {
        Home::new(self.unix_home(has_alias).join(".radicle")).unwrap()
    }

    /// Root of the user's workspace, unchanged by [`Self::cd`].
    /// Tests that need to act on multiple repositories should create
    /// subdirectories within this directory.
    pub fn work(&self, has_alias: &impl HasAlias) -> PathBuf {
        self.unix_home(has_alias).join("work")
    }

    /// Starting directory for this user in subsequent examples.
    pub fn cwd(&self, user: &impl HasAlias) -> PathBuf {
        self.working_dirs
            .get(user.alias())
            .cloned()
            .unwrap_or_else(|| self.work(user))
    }

    /// Change the user's starting directory. A `cd` in an example only
    /// affects the remainder of that formula.
    #[track_caller]
    pub fn cd(&mut self, user: &impl HasAlias, path: impl AsRef<Path>) {
        let path = self.cwd(user).join(path);
        assert!(path.is_dir(), "expected a directory at {}", path.display());
        self.working_dirs.insert(user.alias().clone(), path);
    }

    /// Create a new default configuration.
    pub fn config(&self, alias: &str) -> profile::Config {
        let alias = Alias::new(alias);
        profile::Config {
            node: node::Config::test(alias),
            cli: radicle::cli::Config { hints: false },
            public_explorer: radicle::explorer::Explorer::default(),
            preferred_seeds: vec![],
            web: radicle::web::Config::default(),
        }
    }

    /// Create a new profile in this environment.
    /// This should be used when a running node is not required.
    /// Using this function is only necessary if the desired configuration
    /// differs from the default provided by [`Environment::config`] as
    /// for this default the convenience function [`Environment::profile`]
    /// is provided.
    pub fn profile_with(&mut self, config: profile::Config) -> Profile {
        let alias = config.alias().clone();
        let home = self.rad_home(&alias);
        let seed = radicle::crypto::Seed::new([!(self.users.len() as u8); 32]);
        let keypair = SigningKey::from_seed(seed);
        let public_key = keypair.public_key();
        let policies_db = home.node().join(POLICIES_DB_FILE);
        let cobs_db = home.cobs().join(COBS_DB_FILE);

        config.write(&home.config()).unwrap();

        let storage = Storage::open(
            home.storage(),
            radicle::git::UserInfo {
                alias: alias.clone(),
                key: *public_key,
            },
        )
        .unwrap();

        let mut db = home.cobs_db_mut().unwrap();
        db.migrate(&storage, radicle::cob::migrate::ignore).unwrap();

        policy::Store::open(policies_db).unwrap();
        home.database_mut(node::db::config::Config::default())
            .unwrap()
            .init(
                public_key,
                config.node.features(),
                &alias,
                &config.node.user_agent(),
                LocalTime::now().into(),
                config.node.external_addresses.iter(),
            )
            .unwrap();

        radicle::cob::cache::Store::open(cobs_db).unwrap();

        transport::local::register(storage.clone());
        let keystore = Keystore::new(&home.keys());
        keystore.store(&keypair, "radicle", None).unwrap();

        self.users.insert(alias, *public_key);

        Profile {
            home,
            storage,
            keystore,
            public_key: *public_key,
            config,
        }
    }

    /// Create a new profile using the default configuration from [`Environment::config`].
    pub fn profile(&mut self, alias: &'static str) -> Profile {
        self.profile_with(self.config(alias))
    }

    /// Create a new node in this environment. This should be used when a running node
    /// is required. Use [`Environment::profile`] otherwise.
    /// Using this function is only necessary when the node configuration differs
    /// from the standard ones ([`config::node`], [`config::relay`], [`config::seed`]),
    /// as for each of them a convenience function
    /// (resp. [`Environment::node`], [`Environment::relay`], [`Environment::seed`]).
    /// is provided to reduce boilerplate.
    pub fn node_with(&mut self, node: Config) -> Node {
        let alias = node.alias.clone();
        let profile = self.profile_with(profile::Config {
            node,
            ..self.config(alias.as_ref())
        });
        Node::new(profile)
    }

    /// Convenience method for creating a [`Node`]
    /// using configuration [`config::node`] within this [`Environment`].
    pub fn node(&mut self, alias: &'static str) -> Node {
        self.node_with(config::node(alias))
    }

    /// Convenience method for creating a [`Node`]
    /// using configuration [`config::relay`] within this [`Environment`].
    pub fn relay(&mut self, alias: &'static str) -> Node {
        self.node_with(config::relay(alias))
    }

    /// Convenience method for creating a [`Node`]
    /// using configuration [`config::seed`] within this [`Environment`].
    pub fn seed(&mut self, alias: &'static str) -> Node {
        self.node_with(config::seed(alias))
    }

    /// Convenience method for placing repository fixture into the
    /// directory returned by [`Environment::work`] for the user.
    /// Use this only in tests that act on *a single repository* only.
    /// For tests that need to act on multiple repositories,
    /// create the repositories as subdirectories of the working
    /// directory returned by [`Environment::work`].
    pub fn repository(&self, has_alias: &impl HasAlias) -> (git::raw::Repository, git::raw::Oid) {
        radicle::test::fixtures::repository(self.work(has_alias).as_path())
    }

    /// Convenience method for executing multiple test formulas with standard configuration.
    #[track_caller]
    pub fn tests(
        &self,
        test_files: impl IntoIterator<Item = &'static str>,
        subject: &impl HasAlias,
    ) -> Result<(), Box<dyn std::error::Error>> {
        for test_file in test_files {
            self.test(test_file, subject)?;
        }

        Ok(())
    }

    /// Convenience method for creating exactly one profile with alias "alice"
    /// and running tests within it.
    #[track_caller]
    pub fn alice(test_files: impl IntoIterator<Item = &'static str>) {
        let mut env = Environment::new();
        let alice = env.profile("alice");
        env.repository(&alice);
        env.tests(test_files, &alice).unwrap();
    }
}

pub trait HasAlias {
    fn alias(&self) -> &Alias;
}

impl HasAlias for Alias {
    fn alias(&self) -> &Alias {
        self
    }
}

impl HasAlias for Node {
    fn alias(&self) -> &Alias {
        &self.config.alias
    }
}

impl HasAlias for Profile {
    fn alias(&self) -> &Alias {
        self.config.alias()
    }
}

impl HasAlias for NodeHandle {
    fn alias(&self) -> &Alias {
        &self.alias
    }
}
