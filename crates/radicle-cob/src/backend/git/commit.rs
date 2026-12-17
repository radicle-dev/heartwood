mod trailers;

use std::str;

use git2::ObjectType;
use oid::Oid;

use trailers::Trailers;

pub(super) type Commit = metadata::commit::CommitData<Oid, Oid>;
pub(super) type ParsedCommit<'a> = metadata::commit::ParsedCommit<'a, Oid, Oid>;

/// Parse a COB commit using libgit2's trailer rules.
pub(super) fn parse(data: &[u8]) -> Result<ParsedCommit<'_>, error::Read> {
    let buffer = str::from_utf8(data).map_err(error::Parse::from)?;
    ParsedCommit::parse_with(buffer, |message| {
        let trailers = Trailers::parse(message)?;
        let message = message
            .strip_suffix(&trailers.to_string(": "))
            .unwrap_or(message)
            .to_owned();
        Ok((message, trailers.iter().map(|t| t.to_owned()).collect()))
    })
    .map_err(error::Read::Parse)
}

/// Check the referenced objects before writing the commit.
pub(super) fn write(repo: &git2::Repository, commit: &Commit) -> Result<Oid, error::Write> {
    let odb = repo.odb().map_err(error::Write::Odb)?;
    for parent in commit.parents() {
        verify_object(&odb, &parent, ObjectType::Commit)?;
    }
    verify_object(&odb, commit.tree(), ObjectType::Tree)?;

    Ok(odb
        .write(ObjectType::Commit, commit.to_string().as_bytes())?
        .into())
}

fn verify_object(odb: &git2::Odb, oid: &Oid, expected: ObjectType) -> Result<(), error::Write> {
    use git2::{Error, ErrorClass, ErrorCode};

    let (_, kind) = odb
        .read_header(oid.into())
        .map_err(|err| error::Write::OdbRead {
            oid: oid.into(),
            err,
        })?;
    if kind != expected {
        Err(error::Write::NotCommit {
            oid: oid.into(),
            err: Error::new(
                ErrorCode::NotFound,
                ErrorClass::Object,
                format!("Object '{oid}' is not expected object type {expected}"),
            ),
        })
    } else {
        Ok(())
    }
}

pub mod error {
    use std::str;

    use thiserror::Error;

    #[derive(Debug, Error)]
    pub enum Write {
        #[error(transparent)]
        Git(#[from] git2::Error),
        #[error("the parent '{oid}' provided is not a commit object")]
        NotCommit {
            oid: git2::Oid,
            #[source]
            err: git2::Error,
        },
        #[error("failed to access git odb")]
        Odb(#[source] git2::Error),
        #[error("failed to read '{oid}' from git odb")]
        OdbRead {
            oid: git2::Oid,
            #[source]
            err: git2::Error,
        },
    }

    #[derive(Debug, Error)]
    pub enum Read {
        #[error(transparent)]
        Git(#[from] git2::Error),
        #[error(transparent)]
        Parse(#[from] Parse),
    }

    #[derive(Debug, Error)]
    pub enum Parse {
        #[error(transparent)]
        Git(#[from] git2::Error),
        #[error(transparent)]
        Commit(#[from] metadata::commit::ParseError),
        #[error(transparent)]
        Utf8(#[from] str::Utf8Error),
    }
}
