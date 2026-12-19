use std::path::Path;

use radicle::node::Alias;
use radicle::profile::env;

use radicle_cli_test::TestFormula;

use super::environment::{Environment, HasAlias};

impl Environment {
    /// Run an example with `subject` as the default user.
    pub fn test(
        &self,
        test_file: &str,
        subject: &impl HasAlias,
    ) -> Result<(), Box<dyn std::error::Error>> {
        self.prepare(test_file, Some(subject.alias()))?.run()?;

        Ok(())
    }

    /// Register every profile for named blocks such as `~alice`.
    /// With a single profile, unnamed blocks also run as that user.
    /// Otherwise they run in the test's root directory.
    pub fn formula(&self, test_file: &str) -> Result<TestFormula, Box<dyn std::error::Error>> {
        let default = match self.users.as_slice() {
            [user] => Some(user),
            _ => None,
        };
        self.prepare(test_file, default)
    }

    fn prepare(
        &self,
        test_file: &str,
        default: Option<&Alias>,
    ) -> Result<TestFormula, Box<dyn std::error::Error>> {
        const RAD_SEED: &str = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

        // File blocks are written relative to the root when loading the example.
        let root = default.map_or_else(|| self.tempdir(), |user| self.cwd(user));
        let mut formula = TestFormula::new(root);
        if let Some(user) = default {
            formula.default_user(user);
        }

        // Examples such as `rad-auth` start without an initialized profile.
        let extra = default.filter(|user| !self.users.contains(user));
        for user in self.users.iter().chain(extra) {
            let home = self.rad_home(user);
            let config = self.unix_home(user).join(".jjconfig.toml");
            formula.home(
                user,
                self.cwd(user),
                [
                    ("RAD_HOME", home.path().display()),
                    ("JJ_CONFIG", config.display()),
                ],
            );
        }

        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
        formula
            .env("GIT_AUTHOR_DATE", "1671125284")
            .env("GIT_AUTHOR_EMAIL", "radicle@localhost")
            .env("GIT_AUTHOR_NAME", "radicle")
            .env("GIT_COMMITTER_DATE", "1671125284")
            .env("GIT_COMMITTER_EMAIL", "radicle@localhost")
            .env("GIT_COMMITTER_NAME", "radicle")
            .env("JJ_USER", "Test User")
            .env("JJ_EMAIL", "test.user@example.com")
            .env("JJ_OP_HOSTNAME", "host.example.com")
            .env("JJ_OP_USERNAME", "test-username")
            .env("JJ_TZ_OFFSET_MINS", "660")
            .env("EDITOR", "true")
            .env("TZ", "UTC")
            .env("LANG", "C")
            .env(env::RAD_PASSPHRASE, "radicle")
            .env(env::RAD_KEYGEN_SEED, RAD_SEED)
            .env(env::RAD_RNG_SEED, "0")
            .env(env::RAD_LOCAL_TIME, "1671125284")
            .envs(radicle::git::env::GIT_DEFAULT_CONFIG)
            .build(&[
                ("radicle-remote-helper", "git-remote-rad"),
                ("radicle-cli", "rad"),
            ])
            .file(base.join(format!("{test_file}.md")))?;

        Ok(formula)
    }
}
