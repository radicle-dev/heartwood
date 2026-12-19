pub(crate) mod args;
pub(crate) use args::Error;

pub mod format;
pub mod io;
pub(crate) use io::signer;
pub mod cob;
pub mod comment;
pub mod highlight;
pub mod issue;
pub mod json;
pub mod patch;
pub mod upload_pack;

pub(crate) use radicle_term::*;

use radicle::profile::{Home, Profile};

/// Context passed to all commands.
pub trait Context {
    /// Return the currently active profile, or an error if no profile is active.
    fn profile(&self) -> Result<Profile, anyhow::Error>;
    /// Return the Radicle home.
    fn home(&self) -> Result<Home, std::io::Error>;
}

impl Context for Profile {
    fn profile(&self) -> Result<Profile, anyhow::Error> {
        Ok(self.clone())
    }

    fn home(&self) -> Result<Home, std::io::Error> {
        Ok(self.home.clone())
    }
}

/// Gets the default profile. Fails if there is no profile.
pub struct DefaultContext;

impl Context for DefaultContext {
    fn home(&self) -> Result<Home, std::io::Error> {
        radicle::profile::home()
    }

    fn profile(&self) -> Result<Profile, anyhow::Error> {
        match Profile::load() {
            Ok(profile) => Ok(profile),
            Err(radicle::profile::Error::NotFound(path)) => Err(args::Error::with_hint(
                anyhow::anyhow!("Radicle profile not found in '{}'.", path.display()),
                "To setup your Radicle profile, run `rad auth`.",
            )
            .into()),
            Err(radicle::profile::Error::LoadConfig(e)) => Err(e.into()),
            Err(e) => Err(anyhow::anyhow!("Could not load Radicle profile: {e}")),
        }
    }
}

pub fn fail(error: &anyhow::Error) {
    let err = error.to_string();
    let err = err.trim_end();

    for line in err.lines() {
        io::error(line);
    }

    // Catch common node errors, and offer a hint.
    if let Some(e) = error.downcast_ref::<radicle::node::Error>()
        && e.is_connection_err()
    {
        io::hint("to start your node, run `rad node start`.");
    }
    if let Some(Error::WithHint { hint, .. }) = error.downcast_ref::<Error>() {
        io::hint(hint);
    }
    if let Some(hint) = cache_update_hint(error) {
        io::hint(hint);
    }
}

/// A hint for when an issue or patch was saved, but the local cache that the
/// typed lists read from could not be updated afterwards.
///
/// Running the command again would save the change a second time, for example
/// as a second issue, so point to the targeted repair instead.
fn cache_update_hint(error: &anyhow::Error) -> Option<String> {
    let hint = |kind: &str, id: &dyn std::fmt::Display| {
        format!(
            "{kind} {id} was saved; only your local list is out of date. Don't repeat \
             the command, which would save it again. Once the cause is fixed, run \
             `rad {kind} cache {id}`."
        )
    };
    error.chain().find_map(|cause| {
        if let Some(radicle::issue::Error::CacheUpdate { id, .. }) = cause.downcast_ref() {
            Some(hint("issue", id))
        } else if let Some(radicle::patch::Error::CacheUpdate { id, .. }) = cause.downcast_ref() {
            Some(hint("patch", id))
        } else {
            None
        }
    })
}

#[cfg(test)]
mod test {
    use super::cache_update_hint;
    use radicle::cob::ObjectId;
    use std::str::FromStr as _;

    #[test]
    fn cache_update_hint_names_the_saved_object() {
        let id = ObjectId::from_str("d87dcfe8c2b3200e78b128d9b959cfdf7063fefe").unwrap();
        let cause = radicle::issue::Error::CacheUpdate {
            id,
            err: "database is locked".into(),
        };
        // The error usually reaches the printer wrapped in other errors.
        let error = anyhow::Error::from(cause).context("failed to open issue");

        let hint = cache_update_hint(&error).unwrap();
        assert!(hint.starts_with(&format!("issue {id} was saved")), "{hint}");
        assert!(hint.contains(&format!("`rad issue cache {id}`")), "{hint}");

        let patch = anyhow::Error::from(radicle::patch::Error::CacheUpdate {
            id,
            err: "disk full".into(),
        });
        assert!(
            cache_update_hint(&patch)
                .unwrap()
                .contains("`rad patch cache")
        );

        assert!(cache_update_hint(&anyhow::anyhow!("something else")).is_none());
    }
}
