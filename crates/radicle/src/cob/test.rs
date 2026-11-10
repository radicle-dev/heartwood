use std::marker::PhantomData;
use std::ops::Deref;

use nonempty::NonEmpty;
use radicle_oid::ObjectFormat;
use serde::{Deserialize, Serialize};

use crate::cob::op::Op;
use crate::cob::store::encoding;
use crate::cob::{Entry, History, Manifest, Timestamp, VerifiedSignature, Version};
use crate::crypto::ExtendedSignature;
use crate::git::{self, Oid};
use crate::prelude::Did;
use crate::profile::env;
use crate::test::arbitrary;

use super::store::{Cob, CobWithType};
use super::thread;

/// Convenience type for building histories.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryBuilder<T> {
    history: History,
    resource: Option<Oid>,
    time: Timestamp,
    witness: PhantomData<T>,
    format: ObjectFormat,
}

impl<T> AsRef<History> for HistoryBuilder<T> {
    fn as_ref(&self) -> &History {
        &self.history
    }
}

impl HistoryBuilder<thread::Thread> {
    pub fn comment(
        &mut self,
        body: impl ToString,
        reply_to: Option<thread::CommentId>,
        signer: &impl crypto::Signer,
    ) -> Oid {
        let action = thread::Action::Comment {
            body: body.to_string(),
            reply_to,
        };
        self.commit(&action, signer)
    }
}

impl<T: Cob> HistoryBuilder<T>
where
    T: CobWithType,
    T::Action: for<'de> Deserialize<'de> + Serialize + Eq + 'static,
{
    pub fn new(
        actions: &[T::Action],
        time: Timestamp,
        signer: &impl crypto::Signer,
        format: ObjectFormat,
    ) -> HistoryBuilder<T> {
        let resource = Some(arbitrary::oid(format));
        let revision = arbitrary::oid(format);
        let (contents, oids): (Vec<Vec<u8>>, Vec<Oid>) = actions
            .iter()
            .map(|a| encoded::<T>(a, time, [], signer, format))
            .unzip();
        let contents = NonEmpty::from_vec(contents).unwrap();
        let root = oids.first().unwrap();
        let manifest = Manifest::new(T::type_name().clone(), Version::default());
        let signature = VerifiedSignature::tree(ExtendedSignature::try_sign(signer, &[0]).unwrap());
        let change = Entry {
            id: *root,
            signature,
            resource,
            contents,
            timestamp: time.as_secs(),
            revision,
            parents: vec![],
            related: vec![],
            manifest,
        };

        Self {
            history: History::new_from_root(change),
            time,
            resource,
            witness: PhantomData,
            format,
        }
    }

    #[must_use]
    pub fn root(&self) -> &Entry {
        self.history.root()
    }

    pub fn merge(&mut self, other: Self) {
        self.history.merge(other.history);
    }

    pub fn commit(&mut self, action: &T::Action, signer: &impl crypto::Signer) -> crate::git::Oid {
        let timestamp = self.time;
        let tips = self.tips();
        let revision = arbitrary::oid(self.format);
        let (data, oid) = encoded::<T>(action, timestamp, tips, signer, self.format);
        let manifest = Manifest::new(T::type_name().clone(), Version::default());
        let signature =
            VerifiedSignature::tree(ExtendedSignature::try_sign(signer, data.as_slice()).unwrap());
        let change = Entry {
            id: oid,
            signature,
            resource: self.resource,
            contents: NonEmpty::new(data),
            timestamp: timestamp.as_secs(),
            revision,
            parents: vec![],
            related: vec![],
            manifest,
        };
        self.history.extend(change);

        oid
    }
}

impl<A> Deref for HistoryBuilder<A> {
    type Target = History;

    fn deref(&self) -> &Self::Target {
        &self.history
    }
}

/// Create a new test history.
pub fn history<T>(
    actions: &[T::Action],
    time: Timestamp,
    signer: &impl crypto::Signer,
    format: ObjectFormat,
) -> HistoryBuilder<T>
where
    T: Cob + CobWithType,
    T::Action: Serialize + Eq + 'static,
{
    HistoryBuilder::new(actions, time, signer, format)
}

/// An extension trait that provides convenience methods for creating operations.
pub trait SignerOpExt: crypto::Signer {
    /// Create a new operation.
    fn op_with<T>(
        &mut self,
        actions: impl IntoIterator<Item = T::Action>,
        identity: Option<Oid>,
        timestamp: Timestamp,
        format: ObjectFormat,
    ) -> Op<T::Action>
    where
        T: Cob + CobWithType,
        T::Action: Clone + Serialize,
    {
        let actions = actions.into_iter().collect::<Vec<_>>();
        let data = encoding::encode(serde_json::json!({
            "action": actions,
            "nonce": fastrand::u64(..),
        }))
        .unwrap();

        let oid = crate::git::raw::Oid::hash_object_ext(
            crate::git::raw::ObjectType::Blob,
            &data,
            format.into(),
        )
        .unwrap();

        let id = oid.into();
        let author = self.did().into();
        let actions = NonEmpty::from_vec(actions).unwrap();
        let manifest = Manifest::new(T::type_name().clone(), Version::default());
        let parents = vec![];
        let related = vec![];

        Op {
            id,
            actions,
            author,
            parents,
            related,
            timestamp,
            identity,
            manifest,
        }
    }

    /// Create a new operation.
    fn op<T>(
        &mut self,
        actions: impl IntoIterator<Item = T::Action>,
        format: ObjectFormat,
    ) -> Op<T::Action>
    where
        T: Cob + CobWithType,
        T::Action: Clone + Serialize,
    {
        let identity = arbitrary::oid(format);
        let timestamp = env::commit_time();

        self.op_with::<T>(actions, Some(identity), timestamp.into(), format)
    }

    /// Get the [`Did`] corresponding to the verifying key of the signer.
    fn did(&self) -> Did {
        Did::from(self.verifying_key().public_key())
    }
}

impl<Signer> SignerOpExt for Signer where Signer: crypto::Signer {}

/// Encode an action and return its hash.
///
/// Doesn't encode in the same way as we do in production, but attempts to include the same data
/// that feeds into the hash entropy, so that changing any input will change the resulting oid.
fn encoded<T: Cob>(
    action: &T::Action,
    timestamp: Timestamp,
    parents: impl IntoIterator<Item = Oid>,
    signer: &impl crypto::Signer,
    format: ObjectFormat,
) -> (Vec<u8>, crate::git::Oid) {
    use radicle_git_metadata::{
        author::{Author, Time},
        commit::{CommitData, headers::Headers, trailers::OwnedTrailer},
    };

    let data = encoding::encode(action).unwrap();

    let oid = crate::git::raw::Oid::hash_object_ext(
        crate::git::raw::ObjectType::Blob,
        &data,
        format.into(),
    )
    .unwrap();

    let parents = parents.into_iter().map(|o| o.into());
    let author = Author {
        name: "radicle".to_owned(),
        email: signer.verifying_key().public_key().to_human(),
        time: Time::new(timestamp.as_secs() as i64, 0),
    };
    let commit = CommitData::<git::raw::Oid, git::raw::Oid>::new::<_, _, OwnedTrailer>(
        oid,
        parents,
        author.clone(),
        author,
        Headers::new(),
        String::default(),
        [],
    )
    .to_string();

    let hash = crate::git::raw::Oid::hash_object_ext(
        crate::git::raw::ObjectType::Commit,
        commit.as_bytes(),
        format.into(),
    )
    .unwrap();

    (data, hash.into())
}

/// Write a commit that holds `doc` as `embeds/radicle.json`.
/// The commit is not a revision of the repository identity.
#[must_use]
pub fn forge_identity(repo: &git::raw::Repository, doc: &crate::identity::Doc) -> Oid {
    let (_, bytes) = doc
        .encode(repo.object_format().try_into().unwrap())
        .unwrap();
    let blob = repo.blob(&bytes).unwrap();
    let mut embeds = repo.treebuilder(None).unwrap();
    embeds
        .insert(*crate::identity::doc::PATH, blob, 0o100644)
        .unwrap();
    let embeds = embeds.write().unwrap();
    let mut tree = repo.treebuilder(None).unwrap();
    tree.insert("embeds", embeds, 0o040000).unwrap();
    let tree = repo.find_tree(tree.write().unwrap()).unwrap();
    let sig =
        git::raw::Signature::new("forger", "forger@localhost", &git::raw::Time::new(0, 0)).unwrap();

    repo.commit(None, &sig, &sig, "Forged identity", &tree, &[])
        .unwrap()
        .into()
}

/// Store a change by `signer` on the object `id`, with `resource` as its
/// identity commit. Then point the ref of `signer` for the object at it.
pub fn store_change<T: CobWithType>(
    repo: &crate::storage::git::Repository,
    signer: &impl crypto::Signer,
    resource: Oid,
    id: &crate::cob::ObjectId,
    action: &impl Serialize,
) {
    let entry = store::<T>(repo, signer, resource, vec![**id], [action]);

    crate::cob::object::Storage::update(repo, signer.public_key(), T::type_name(), id, &entry)
        .unwrap();
}

/// Store the root change of a new object by `signer`, with `resource` as its
/// identity commit. Then point the ref of `signer` for the object at it.
pub fn store_root<T: CobWithType, A: Serialize>(
    repo: &crate::storage::git::Repository,
    signer: &impl crypto::Signer,
    resource: Oid,
    actions: impl IntoIterator<Item = A>,
) -> crate::cob::ObjectId {
    let entry = store::<T>(repo, signer, resource, vec![], actions);
    let id = crate::cob::ObjectId::from(entry);

    crate::cob::object::Storage::update(repo, signer.public_key(), T::type_name(), &id, &entry)
        .unwrap();

    id
}

fn store<T: CobWithType>(
    repo: &crate::storage::git::Repository,
    signer: &impl crypto::Signer,
    resource: Oid,
    tips: Vec<Oid>,
    actions: impl IntoIterator<Item = impl Serialize>,
) -> Oid {
    let contents = actions
        .into_iter()
        .map(|action| encoding::encode(action).unwrap())
        .collect::<Vec<_>>();
    let entry = crate::cob::change::Storage::store(
        repo,
        Some(resource),
        vec![],
        signer,
        crate::cob::change::Template {
            version: Default::default(),
            type_name: T::type_name().clone(),
            tips,
            message: "Store change".to_owned(),
            embeds: vec![],
            contents: NonEmpty::from_vec(contents).unwrap(),
        },
    )
    .unwrap();

    entry.id
}
