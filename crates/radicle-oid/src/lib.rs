#![no_std]

//! This is a `no_std` crate which carries the enum [`Oid`] that represents
//! Git object identifiers in SHA-1 and SHA-256 format.
//!
//! # Feature Flags
//!
//! The default features are `sha1` and `std`. At least one of
//! `sha1` or `sha256` must be enabled.
//!
//! ## `sha1`
//!
//! Enables 20-byte SHA-1 object identifiers.
//!
//! ## `sha256`
//!
//! Enables 32-byte SHA-256 object identifiers.
//!
//! ## `std`
//!
//! [`Hash`]: ::doc_std::hash::Hash
//!
//! Enabled by default, since it is expected that most dependents will use the
//! standard library.
//!
//! Provides an implementation of [`Hash`].
//!
//! ## `git2`
//!
//! [`git2::Oid`]: ::git2::Oid
//!
//! Provides conversions to/from [`git2::Oid`].
//!
//! ## `gix`
//!
//! [`ObjectId`]: ::gix_hash::ObjectId
//!
//! Provides conversions to/from [`ObjectId`].
//!
//! ## `schemars`
//!
//! [`JsonSchema`]: ::schemars::JsonSchema
//!
//! Provides an implementation of [`JsonSchema`].
//!
//! ## `serde`
//!
//! [`Serialize`]: ::serde::ser::Serialize
//! [`Deserialize`]: ::serde::de::Deserialize
//!
//! Provides implementations of [`Serialize`] and [`Deserialize`].
//!
//! ## `qcheck`
//!
//! [`qcheck::Arbitrary`]: ::qcheck::Arbitrary
//!
//! Provides implementations of [`qcheck::Arbitrary`].
//!
//! ## `radicle-git-ref-format`
//!
//! [`radicle_git_ref_format::Component`]: ::radicle_git_ref_format::Component
//! [`radicle_git_ref_format::RefString`]: ::radicle_git_ref_format::RefString
//!
//! Conversion to [`radicle_git_ref_format::Component`]
//! (and also [`radicle_git_ref_format::RefString`]).

#[cfg(doc)]
extern crate std as doc_std;

extern crate alloc;

#[cfg(not(any(feature = "sha1", feature = "sha256")))]
compile_error!("At least one of the `sha1` or `sha256` features must be enabled.");

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[non_exhaustive]
pub enum ObjectFormat {
    #[cfg(feature = "sha1")]
    Sha1 = 1,
    #[cfg(feature = "sha256")]
    Sha256 = 2,
}

impl ObjectFormat {
    /// The name of this object format, as used in Git.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            #[cfg(feature = "sha1")]
            ObjectFormat::Sha1 => {
                // See <https://github.com/git/git/blob/v2.55.0/hash.c#L201>.
                "sha1"
            }
            #[cfg(feature = "sha256")]
            ObjectFormat::Sha256 => {
                // See <https://github.com/git/git/blob/v2.55.0/hash.c#L217>.
                "sha256"
            }
        }
    }
}

#[derive(PartialEq, Eq, Ord, PartialOrd, Clone, Copy)]
#[non_exhaustive]
pub enum Oid {
    #[cfg(feature = "sha1")]
    Sha1([u8; Self::LEN_SHA1]),
    #[cfg(feature = "sha256")]
    Sha256([u8; Self::LEN_SHA256]),
}

/// Conversions to/from SHA-1.
// Note that we deliberately do not implement `From<[u8; 20]>` and `Into<[u8; 20]>`,
// for forwards compatibility: What if another hash with digests of the same
// length becomes popular?
#[cfg(feature = "sha1")]
impl Oid {
    /// The length of a SHA-1 object identifier in bytes.
    pub const LEN_SHA1: usize = 20;

    /// A SHA-1 object identifier with all digest bytes set to zero.
    /// This is sometimes used as a sentinel value to indicate the absence of
    /// an object.
    /// To compare whether an object identifier is zero, prefer the method
    /// [`Oid::is_zero`] over checking equality with this constant.
    pub const ZERO_SHA1: Self = Self::Sha1([0u8; Self::LEN_SHA1]);

    #[must_use]
    pub fn from_sha1(digest: [u8; Self::LEN_SHA1]) -> Self {
        Self::Sha1(digest)
    }

    #[must_use]
    pub fn into_sha1(&self) -> Option<[u8; Self::LEN_SHA1]> {
        match self {
            Oid::Sha1(digest) => Some(*digest),
            #[cfg(feature = "sha256")]
            _ => None,
        }
    }
}

/// Conversions to/from SHA-256.
#[cfg(feature = "sha256")]
impl Oid {
    /// The length of a SHA-256 object identifier in bytes.
    pub const LEN_SHA256: usize = 32;

    /// A SHA-256 object identifier with all digest bytes set to zero.
    /// This is sometimes used as a sentinel value to indicate the absence of
    /// an object.
    /// To compare whether an object identifier is zero, prefer the method
    /// [`Oid::is_zero`] over checking equality with this constant.
    pub const ZERO_SHA256: Self = Self::Sha256([0u8; Self::LEN_SHA256]);

    #[must_use]
    pub fn from_sha256(digest: [u8; Self::LEN_SHA256]) -> Self {
        Self::Sha256(digest)
    }

    #[must_use]
    pub fn into_sha256(&self) -> Option<[u8; Self::LEN_SHA256]> {
        match self {
            Oid::Sha256(digest) => Some(*digest),
            #[cfg(feature = "sha1")]
            _ => None,
        }
    }
}

/// Interaction with zero.
impl Oid {
    /// Test whether all bytes in this object identifier are zero.
    /// See also [`::git2::Oid::is_zero`].
    #[must_use]
    pub fn is_zero(&self) -> bool {
        <Self as AsRef<[u8]>>::as_ref(self).iter().all(|b| *b == 0)
    }

    #[must_use]
    pub fn zero(format: ObjectFormat) -> Self {
        match format {
            #[cfg(feature = "sha1")]
            ObjectFormat::Sha1 => Self::ZERO_SHA1,
            #[cfg(feature = "sha256")]
            ObjectFormat::Sha256 => Self::ZERO_SHA256,
        }
    }
}

impl Oid {
    #[must_use]
    pub fn object_format(&self) -> ObjectFormat {
        match self {
            #[cfg(feature = "sha1")]
            Oid::Sha1(_) => ObjectFormat::Sha1,
            #[cfg(feature = "sha256")]
            Oid::Sha256(_) => ObjectFormat::Sha256,
        }
    }

    #[allow(clippy::len_without_is_empty)]
    #[must_use]
    pub fn len(&self) -> usize {
        match self {
            #[cfg(feature = "sha1")]
            Oid::Sha1(_) => Self::LEN_SHA1,
            #[cfg(feature = "sha256")]
            Oid::Sha256(_) => Self::LEN_SHA256,
        }
    }
}

impl AsRef<[u8]> for Oid {
    fn as_ref(&self) -> &[u8] {
        match self {
            #[cfg(feature = "sha1")]
            Oid::Sha1(array) => array,
            #[cfg(feature = "sha256")]
            Oid::Sha256(array) => array,
        }
    }
}

impl From<Oid> for alloc::boxed::Box<[u8]> {
    fn from(oid: Oid) -> Self {
        match oid {
            #[cfg(feature = "sha1")]
            Oid::Sha1(array) => alloc::boxed::Box::new(array),
            #[cfg(feature = "sha256")]
            Oid::Sha256(array) => alloc::boxed::Box::new(array),
        }
    }
}

pub mod str {
    use super::Oid;
    use core::str;

    /// Length of the string representation of a SHA-1 digest in hexadecimal notation.
    #[cfg(feature = "sha1")]
    pub(super) const SHA1_DIGEST_STR_LEN: usize = Oid::LEN_SHA1 * 2;

    /// Length of the string representation of a SHA-256 digest in hexadecimal notation.
    #[cfg(feature = "sha256")]
    pub(super) const SHA256_DIGEST_STR_LEN: usize = Oid::LEN_SHA256 * 2;

    /// Hexadecimal digest lengths in ascending order.
    pub(super) const DIGEST_STR_LENS: &[usize] = &[
        #[cfg(feature = "sha1")]
        SHA1_DIGEST_STR_LEN,
        #[cfg(feature = "sha256")]
        SHA256_DIGEST_STR_LEN,
    ];

    impl str::FromStr for Oid {
        type Err = error::ParseOidError;

        fn from_str(s: &str) -> Result<Self, Self::Err> {
            fn decode<const N: usize>(s: &str) -> Result<[u8; N], error::ParseOidError> {
                let mut bytes = [0; N];
                for (offset, ch) in s.char_indices() {
                    let index = offset / 2;
                    let digit = u8::from_str_radix(ch.encode_utf8(&mut [0; 4]), 16)
                        .map_err(|source| error::ParseOidError::At { index, source })?;
                    let byte = bytes
                        .get_mut(index)
                        .ok_or(error::ParseOidError::Len(s.len()))?;
                    *byte = (*byte << 4) | digit;
                }
                Ok(bytes)
            }

            match s.len() {
                #[cfg(feature = "sha1")]
                SHA1_DIGEST_STR_LEN => decode(s).map(Self::Sha1),
                #[cfg(feature = "sha256")]
                SHA256_DIGEST_STR_LEN => decode(s).map(Self::Sha256),
                len => Err(error::ParseOidError::Len(len)),
            }
        }
    }

    pub mod error {
        use core::{fmt, num};

        pub enum ParseOidError {
            Len(usize),
            At {
                index: usize,
                source: num::ParseIntError,
            },
        }

        impl fmt::Display for ParseOidError {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                use ParseOidError::*;
                match self {
                    Len(len) => {
                        write!(f, "invalid length (have {len}, want ")?;
                        for (i, length) in super::DIGEST_STR_LENS.iter().enumerate() {
                            if i > 0 {
                                f.write_str(" or ")?;
                            }
                            write!(f, "{length}")?;
                        }
                        f.write_str(")")
                    }
                    At { index, source } => write!(
                        f,
                        "parse error at byte {index} (characters {} and {}): {source}",
                        index * 2,
                        index * 2 + 1
                    ),
                }
            }
        }

        impl fmt::Debug for ParseOidError {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(self, f)
            }
        }

        impl core::error::Error for ParseOidError {
            fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
                match self {
                    ParseOidError::At { source, .. } => Some(source),
                    _ => None,
                }
            }
        }
    }

    pub use error::ParseOidError;

    #[cfg(test)]
    mod test {
        use super::*;
        use alloc::string::ToString;
        use qcheck_macros::quickcheck;

        #[cfg(feature = "sha1")]
        mod sha1 {
            use super::*;

            #[test]
            fn fixture() {
                assert_eq!(
                    "123456789abcdef0123456789abcdef012345678"
                        .parse::<Oid>()
                        .unwrap(),
                    Oid::from_sha1([
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                        0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                    ])
                );
            }

            #[test]
            fn zero() {
                assert_eq!(
                    "0000000000000000000000000000000000000000"
                        .parse::<Oid>()
                        .unwrap(),
                    Oid::ZERO_SHA1
                );
            }
        }

        #[cfg(feature = "sha256")]
        mod sha256 {
            use super::*;

            #[test]
            fn fixture() {
                assert_eq!(
                    "123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0"
                        .parse::<Oid>()
                        .unwrap(),
                    Oid::from_sha256([
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                        0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0,
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0,
                    ])
                );
            }

            #[test]
            fn zero() {
                assert_eq!(
                    "0000000000000000000000000000000000000000000000000000000000000000"
                        .parse::<Oid>()
                        .unwrap(),
                    Oid::ZERO_SHA256
                );
            }
        }

        #[test]
        fn parses_enabled_formats() {
            for (digits, enabled) in [(40, cfg!(feature = "sha1")), (64, cfg!(feature = "sha256"))]
            {
                assert_eq!("0".repeat(digits).parse::<Oid>().is_ok(), enabled);
            }
        }

        #[test]
        fn rejects_non_hex_digits() {
            for len in [40, 64] {
                for prefix in ["0é", "+a"] {
                    let input = alloc::format!("{prefix}{}", "0".repeat(len - prefix.len()));
                    assert!(input.parse::<Oid>().is_err());
                }
            }
        }

        #[quickcheck]
        fn git2_roundtrip(oid: Oid) {
            let other = git2::Oid::from(oid);
            assert_eq!(Oid::from(other), oid);
            let other = other.to_string();
            let other = other.parse::<Oid>().unwrap();
            assert_eq!(oid, other);
        }

        #[quickcheck]
        fn gix_roundtrip(oid: Oid) {
            let other = gix_hash::ObjectId::from(oid);
            let other = other.to_string();
            let other = other.parse::<Oid>().unwrap();
            assert_eq!(oid, other);
        }
    }
}

mod fmt {
    use alloc::format;
    use core::fmt;

    use super::Oid;

    impl fmt::Display for Oid {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            match self {
                #[cfg(feature = "sha1")]
                Oid::Sha1(digest) =>
                // SAFETY (for all 20 blocks below): The length of `digest` is
                // known to be `SHA1_DIGEST_LEN`, which is 20.
                // The indices below are manually verified to not be out of bounds.
                format!(
                    "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    unsafe { digest.get_unchecked(0) },
                    unsafe { digest.get_unchecked(1) },
                    unsafe { digest.get_unchecked(2) },
                    unsafe { digest.get_unchecked(3) },
                    unsafe { digest.get_unchecked(4) },
                    unsafe { digest.get_unchecked(5) },
                    unsafe { digest.get_unchecked(6) },
                    unsafe { digest.get_unchecked(7) },
                    unsafe { digest.get_unchecked(8) },
                    unsafe { digest.get_unchecked(9) },
                    unsafe { digest.get_unchecked(10) },
                    unsafe { digest.get_unchecked(11) },
                    unsafe { digest.get_unchecked(12) },
                    unsafe { digest.get_unchecked(13) },
                    unsafe { digest.get_unchecked(14) },
                    unsafe { digest.get_unchecked(15) },
                    unsafe { digest.get_unchecked(16) },
                    unsafe { digest.get_unchecked(17) },
                    unsafe { digest.get_unchecked(18) },
                    unsafe { digest.get_unchecked(19) },
                ).fmt(f),
                #[cfg(feature = "sha256")]
                Oid::Sha256(digest) =>
                // SAFETY (for all 32 blocks below): The length of `digest` is
                // known to be `SHA256_DIGEST_LEN`, which is 32.
                // The indices below are manually verified to not be out of bounds.
                format!(
                    "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    unsafe { digest.get_unchecked(0) },
                    unsafe { digest.get_unchecked(1) },
                    unsafe { digest.get_unchecked(2) },
                    unsafe { digest.get_unchecked(3) },
                    unsafe { digest.get_unchecked(4) },
                    unsafe { digest.get_unchecked(5) },
                    unsafe { digest.get_unchecked(6) },
                    unsafe { digest.get_unchecked(7) },
                    unsafe { digest.get_unchecked(8) },
                    unsafe { digest.get_unchecked(9) },
                    unsafe { digest.get_unchecked(10) },
                    unsafe { digest.get_unchecked(11) },
                    unsafe { digest.get_unchecked(12) },
                    unsafe { digest.get_unchecked(13) },
                    unsafe { digest.get_unchecked(14) },
                    unsafe { digest.get_unchecked(15) },
                    unsafe { digest.get_unchecked(16) },
                    unsafe { digest.get_unchecked(17) },
                    unsafe { digest.get_unchecked(18) },
                    unsafe { digest.get_unchecked(19) },
                    unsafe { digest.get_unchecked(20) },
                    unsafe { digest.get_unchecked(21) },
                    unsafe { digest.get_unchecked(22) },
                    unsafe { digest.get_unchecked(23) },
                    unsafe { digest.get_unchecked(24) },
                    unsafe { digest.get_unchecked(25) },
                    unsafe { digest.get_unchecked(26) },
                    unsafe { digest.get_unchecked(27) },
                    unsafe { digest.get_unchecked(28) },
                    unsafe { digest.get_unchecked(29) },
                    unsafe { digest.get_unchecked(30) },
                    unsafe { digest.get_unchecked(31) },
                ).fmt(f),
            }
        }
    }

    impl fmt::Debug for Oid {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            fmt::Display::fmt(self, f)
        }
    }

    #[cfg(test)]
    mod test {
        use super::*;
        use alloc::string::ToString;
        use qcheck_macros::quickcheck;

        #[cfg(feature = "sha1")]
        mod sha1 {
            use super::*;

            #[test]
            fn fixture() {
                assert_eq!(
                    Oid::from_sha1([
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                        0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                    ])
                    .to_string(),
                    "123456789abcdef0123456789abcdef012345678"
                );
            }

            #[test]
            fn zero() {
                assert_eq!(
                    Oid::ZERO_SHA1.to_string(),
                    "0000000000000000000000000000000000000000"
                );
            }
        }

        #[cfg(feature = "sha256")]
        mod sha256 {
            use super::*;

            #[test]
            fn fixture() {
                assert_eq!(
                    Oid::from_sha256([
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78,
                        0x9a, 0xbc, 0xde, 0xf0, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0,
                        0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0
                    ])
                    .to_string(),
                    "123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef0"
                );
            }

            #[test]
            fn zero() {
                assert_eq!(
                    Oid::ZERO_SHA256.to_string(),
                    "0000000000000000000000000000000000000000000000000000000000000000"
                );
            }
        }

        #[quickcheck]
        fn git2(oid: Oid) {
            assert_eq!(oid.to_string(), git2::Oid::from(oid).to_string());
        }

        #[quickcheck]
        fn gix(oid: Oid) {
            assert_eq!(oid.to_string(), gix_hash::ObjectId::from(oid).to_string());
        }
    }
}

#[cfg(feature = "std")]
mod std {
    extern crate std;

    use super::Oid;

    mod hash {
        use std::hash;

        use super::*;

        #[allow(clippy::derived_hash_with_manual_eq)]
        impl hash::Hash for Oid {
            fn hash<H: hash::Hasher>(&self, state: &mut H) {
                let bytes: &[u8] = self.as_ref();
                std::hash::Hash::hash(bytes, state)
            }
        }
    }
}

#[cfg(any(feature = "gix", test))]
mod gix {
    use gix_hash::ObjectId as Other;

    use super::ObjectFormat;
    use super::Oid;

    impl From<Other> for Oid {
        fn from(other: Other) -> Self {
            match other {
                #[cfg(feature = "sha1")]
                Other::Sha1(digest) => Self::Sha1(digest),
                #[cfg(feature = "sha256")]
                Other::Sha256(digest) => Self::Sha256(digest),
                _ => unimplemented!("conversion from {other:?} into radicle_oid::Oid"),
            }
        }
    }

    impl From<Oid> for Other {
        fn from(oid: Oid) -> Other {
            match oid {
                #[cfg(feature = "sha1")]
                Oid::Sha1(digest) => Other::Sha1(digest),
                #[cfg(feature = "sha256")]
                Oid::Sha256(digest) => Other::Sha256(digest),
            }
        }
    }

    impl core::cmp::PartialEq<Other> for Oid {
        fn eq(&self, other: &Other) -> bool {
            AsRef::<[u8]>::as_ref(self) == other.as_slice()
        }
    }

    impl AsRef<gix_hash::oid> for Oid {
        fn as_ref(&self) -> &gix_hash::oid {
            gix_hash::oid::from_bytes_unchecked(AsRef::<[u8]>::as_ref(self))
        }
    }

    impl From<gix_hash::Kind> for ObjectFormat {
        fn from(kind: gix_hash::Kind) -> Self {
            match kind {
                #[cfg(feature = "sha1")]
                gix_hash::Kind::Sha1 => Self::Sha1,
                #[cfg(feature = "sha256")]
                gix_hash::Kind::Sha256 => Self::Sha256,
                _ => unimplemented!("conversion from {kind:?} into radicle_oid::ObjectFormat"),
            }
        }
    }

    impl From<ObjectFormat> for gix_hash::Kind {
        fn from(format: ObjectFormat) -> Self {
            match format {
                #[cfg(feature = "sha1")]
                ObjectFormat::Sha1 => Self::Sha1,
                #[cfg(feature = "sha256")]
                ObjectFormat::Sha256 => Self::Sha256,
            }
        }
    }

    #[cfg(test)]
    mod test {
        use super::*;
        use gix_hash::Kind;

        #[cfg(feature = "sha1")]
        mod sha1 {
            use super::*;

            #[test]
            fn zero() {
                let other = Other::null(Kind::Sha1);
                assert_eq!(Oid::ZERO_SHA1, other);
                assert_eq!(Oid::from(other), Oid::ZERO_SHA1);
            }
        }

        #[cfg(feature = "sha256")]
        mod sha256 {
            use super::*;

            #[test]
            fn zero() {
                let other = Other::null(Kind::Sha256);
                assert_eq!(Oid::ZERO_SHA256, other);
                assert_eq!(Oid::from(other), Oid::ZERO_SHA256);
            }
        }
    }
}

#[cfg(any(feature = "git2", test))]
mod git2 {
    use ::git2::Oid as Other;

    use super::*;

    #[cfg(feature = "sha1")]
    const EXPECT_SHA1: &str = "git2::Oid must be exactly 20 bytes long";

    #[cfg(feature = "sha256")]
    const EXPECT_SHA256: &str = "git2::Oid must be exactly 32 bytes long";

    impl TryFrom<&Other> for Oid {
        type Error = ::git2::ObjectFormat;

        fn try_from(other: &Other) -> Result<Self, Self::Error> {
            match ObjectFormat::try_from(other.object_format())? {
                #[cfg(feature = "sha1")]
                ObjectFormat::Sha1 => {
                    Ok(Self::Sha1(other.as_bytes().try_into().expect(EXPECT_SHA1)))
                }
                #[cfg(feature = "sha256")]
                ObjectFormat::Sha256 => Ok(Self::Sha256(
                    other.as_bytes().try_into().expect(EXPECT_SHA256),
                )),
            }
        }
    }

    impl From<Other> for Oid {
        /// Converts an ID from a repository with a supported object format.
        ///
        /// # Panics
        ///
        /// Panics for unsupported formats. Use `Oid::try_from(&id)` for IDs
        /// from repositories whose format has not been checked.
        fn from(other: Other) -> Self {
            Self::try_from(&other).expect("unsupported Git object format")
        }
    }

    impl From<Oid> for Other {
        fn from(oid: Oid) -> Self {
            match oid {
                #[cfg(feature = "sha1")]
                Oid::Sha1(array) => Other::from_bytes(&array).expect(EXPECT_SHA1),
                #[cfg(feature = "sha256")]
                Oid::Sha256(array) => Other::from_bytes(&array).expect(EXPECT_SHA256),
            }
        }
    }

    impl From<&Oid> for Other {
        fn from(oid: &Oid) -> Self {
            (*oid).into()
        }
    }

    impl core::cmp::PartialEq<Other> for Oid {
        fn eq(&self, other: &Other) -> bool {
            other.as_bytes() == AsRef::<[u8]>::as_ref(&self)
        }
    }

    impl From<ObjectFormat> for ::git2::ObjectFormat {
        fn from(format: ObjectFormat) -> Self {
            match format {
                #[cfg(feature = "sha1")]
                ObjectFormat::Sha1 => Self::Sha1,
                #[cfg(feature = "sha256")]
                ObjectFormat::Sha256 => Self::Sha256,
            }
        }
    }

    impl TryFrom<::git2::ObjectFormat> for ObjectFormat {
        type Error = ::git2::ObjectFormat;

        fn try_from(format: ::git2::ObjectFormat) -> Result<Self, Self::Error> {
            match format {
                #[cfg(feature = "sha1")]
                ::git2::ObjectFormat::Sha1 => Ok(Self::Sha1),
                #[cfg(feature = "sha256")]
                ::git2::ObjectFormat::Sha256 => Ok(Self::Sha256),
                other => Err(other),
            }
        }
    }

    #[cfg(all(feature = "sha1", test))]
    mod test {
        use super::*;

        #[test]
        fn zero() {
            #[cfg(not(feature = "sha256"))]
            assert_eq!(
                Oid::try_from(&Other::ZERO_SHA256),
                Err(::git2::ObjectFormat::Sha256)
            );
            assert!(Oid::ZERO_SHA1 == Other::ZERO_SHA1);
        }
    }
}

#[cfg(any(test, feature = "qcheck"))]
mod test {
    mod qcheck {
        use ::qcheck::{Arbitrary, Gen};

        use crate::*;

        impl Arbitrary for Oid {
            fn arbitrary(g: &mut Gen) -> Self {
                match ObjectFormat::arbitrary(g) {
                    #[cfg(feature = "sha1")]
                    ObjectFormat::Sha1 => Self::Sha1(Arbitrary::arbitrary(g)),
                    #[cfg(feature = "sha256")]
                    ObjectFormat::Sha256 => Self::Sha256(Arbitrary::arbitrary(g)),
                }
            }
        }

        impl Arbitrary for ObjectFormat {
            fn arbitrary(g: &mut Gen) -> Self {
                *g.choose(&[
                    #[cfg(feature = "sha1")]
                    Self::Sha1,
                    #[cfg(feature = "sha256")]
                    Self::Sha256,
                ])
                .expect("at least one object format is enabled")
            }
        }
    }
}

#[cfg(feature = "serde")]
mod serde {
    mod ser {
        use ::serde::ser;

        use crate::*;

        impl ser::Serialize for Oid {
            fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
            where
                S: ser::Serializer,
            {
                serializer.collect_str(self)
            }
        }
    }

    mod de {
        use core::fmt;

        use ::serde::de;

        use crate::*;

        impl<'de> de::Deserialize<'de> for Oid {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: de::Deserializer<'de>,
            {
                struct OidVisitor;

                impl<'de> de::Visitor<'de> for OidVisitor {
                    type Value = Oid;

                    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                        f.write_str("a hexadecimal Git object identifier")
                    }

                    fn visit_str<E>(self, s: &str) -> Result<Self::Value, E>
                    where
                        E: de::Error,
                    {
                        s.parse().map_err(de::Error::custom)
                    }
                }

                deserializer.deserialize_str(OidVisitor)
            }
        }
    }
}

#[cfg(feature = "radicle-git-ref-format")]
mod radicle_git_ref_format {
    use ::radicle_git_ref_format::{Component, RefString};

    use super::*;

    impl From<&Oid> for Component<'_> {
        fn from(id: &Oid) -> Self {
            Component::from_refstr(RefString::from(id))
                .expect("Git object identifiers are valid component strings")
        }
    }

    impl From<&Oid> for RefString {
        fn from(id: &Oid) -> Self {
            RefString::try_from(alloc::format!("{id}"))
                .expect("Git object identifiers are valid reference strings")
        }
    }
}

#[cfg(feature = "schemars")]
mod schemars {
    use alloc::borrow::Cow;

    use ::schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};

    use super::Oid;

    impl JsonSchema for Oid {
        fn schema_name() -> Cow<'static, str> {
            "Oid".into()
        }

        fn schema_id() -> Cow<'static, str> {
            concat!(module_path!(), "::Oid").into()
        }

        fn json_schema(_: &mut SchemaGenerator) -> Schema {
            use crate::str::DIGEST_STR_LENS;
            use alloc::format;

            let Some((&min, rest)) = DIGEST_STR_LENS.split_first() else {
                unreachable!("at least one object format is enabled");
            };
            let max = rest.last().copied().unwrap_or(min);
            let pattern = if min == max {
                format!("^[0-9a-fA-F]{{{min}}}$")
            } else {
                format!("^([0-9a-fA-F]{{{min}}}|[0-9a-fA-F]{{{max}}})$")
            };

            json_schema!({
                "description": "A hexadecimal Git object identifier",
                "type": "string",
                "maxLength": max,
                "minLength": min,
                "pattern": pattern,
            })
        }
    }
}
