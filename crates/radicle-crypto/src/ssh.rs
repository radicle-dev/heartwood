extern crate alloc;

use alloc::string::{String, ToString as _};

use thiserror::Error;

#[cfg(feature = "std")]
pub mod agent;

#[cfg(feature = "std")]
pub mod keystore;

#[cfg(feature = "std")]
pub use keystore::{Keystore, Passphrase};

#[cfg(test)]
const TEST_KEY: crate::PublicKey = crate::PublicKey::from_bytes([
    208, 232, 92, 138, 225, 114, 116, 99, 156, 177, 148, 93, 65, 93, 198, 25, 46, 203, 79, 37, 145,
    51, 176, 174, 61, 136, 160, 107, 4, 95, 175, 144,
]);

#[derive(Debug, Error)]
#[non_exhaustive]
pub enum ExtendedSignaturePemError {
    #[error(transparent)]
    Ssh(#[from] ssh_key::Error),
    #[error(transparent)]
    Signature(#[from] crate::signature::Error),
    #[error("unsupported signature algorithm: {algorithm}")]
    UnsupportedAlgorithm { algorithm: ssh_key::Algorithm },
}

impl crate::ExtendedSignature {
    /// Convert to OpenSSH standard PEM format.
    pub fn to_pem(&self) -> Result<String, ExtendedSignaturePemError> {
        ssh_key::SshSig::new(
            ssh_key::public::KeyData::from(ssh_key::public::Ed25519PublicKey::from(self.key)),
            String::from("radicle"),
            ssh_key::HashAlg::Sha256,
            ssh_key::Signature::new(ssh_key::Algorithm::Ed25519, self.sig.to_vec())?,
        )?
        .to_pem(ssh_key::LineEnding::LF)
        .map_err(ExtendedSignaturePemError::from)
    }

    /// Create from OpenSSH PEM format.
    pub fn from_pem(pem: impl AsRef<[u8]>) -> Result<Self, ExtendedSignaturePemError> {
        let sig = ssh_key::SshSig::from_pem(pem)?;

        let ssh_key::public::KeyData::Ed25519(key) = sig.public_key() else {
            return Err(ExtendedSignaturePemError::UnsupportedAlgorithm {
                algorithm: sig.public_key().algorithm(),
            });
        };

        Ok(Self {
            key: crate::PublicKey(key.0),
            sig: crate::Signature::try_from(sig.signature().as_bytes())?,
        })
    }
}

pub mod fmt {
    use super::*;
    use crate::PublicKey;

    /// Get the SSH long key from a public key.
    /// This is the output of `ssh-add -L`.
    #[must_use]
    pub fn key(key: &PublicKey) -> String {
        ssh_key::PublicKey::from(ssh_key::public::Ed25519PublicKey(key.0)).to_string()
    }

    /// Get the SSH key fingerprint from a public key.
    /// This is the output of `ssh-add -l`.
    #[must_use]
    pub fn fingerprint(key: &PublicKey) -> String {
        ssh_key::PublicKey::from(ssh_key::public::Ed25519PublicKey(key.0))
            .fingerprint(Default::default())
            .to_string()
    }

    #[cfg(test)]
    mod test {
        use crate::ssh::TEST_KEY;

        #[test]
        fn key() {
            assert_eq!(
                super::key(&TEST_KEY),
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAINDoXIrhcnRjnLGUXUFdxhkuy08lkTOwrj2IoGsEX6+Q"
            );
        }

        #[test]
        fn fingerprint() {
            assert_eq!(
                super::fingerprint(&TEST_KEY),
                "SHA256:gE/Ty4fuXzww49lcnNe9/GI0L7xSEQdFp/v9tOjFwB4"
            );
        }
    }
}
