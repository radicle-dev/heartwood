// Copyright © 2021 The Radicle Link Contributors

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use dag::Dag;
use oid::Oid;

use crate::{
    Address, CollaborativeObject, Entry, EntryId, History, ObjectId, TypeName, change, object,
    object::collaboration::Evaluate,
};

#[derive(Debug, thiserror::Error)]
pub enum EvaluateError {
    #[error("unable to initialize object: {0}")]
    Init(Box<dyn std::error::Error + Sync + Send + 'static>),
    #[error("invalid signature for entry '{0}'")]
    Signature(EntryId),
    #[error("root entry '{0}' missing from graph")]
    MissingRoot(EntryId),
    #[error("root entry '{0}' has parents")]
    RootHasParents(EntryId),
}

/// The graph of changes for a particular collaborative object
pub(super) struct ChangeGraph<'a> {
    address: Address<'a>,
    graph: Dag<Oid, Entry>,
}

/// Entries of one object after reachability checks, before evaluation.
pub struct Entries {
    graph: Dag<Oid, Entry>,
    pruned: BTreeSet<Oid>,
}

impl Entries {
    /// Load the object's entries once using the supplied snapshot of refs.
    pub fn load<S>(storage: &S, refs: &object::Objects, typename: &TypeName, oid: &ObjectId) -> Self
    where
        S: change::Storage<
                ObjectId = Oid,
                Parent = Oid,
                PublicKey = crypto::PublicKey,
                Signature = crypto::Signature,
            >,
    {
        let unpruned = ChangeGraph::load_unpruned(storage, refs, typename, oid);
        let mut pruned = BTreeSet::from_iter(unpruned.graph.keys().copied());
        let (graph, _) = unpruned.prune();
        let graph = graph.map_or_else(Dag::new, |g| g.graph);
        for id in graph.keys() {
            pruned.remove(id);
        }
        Self { graph, pruned }
    }

    /// IDs removed by reachability checks, including transitive dependents.
    #[must_use]
    pub fn pruned(&self) -> &BTreeSet<Oid> {
        &self.pruned
    }

    pub(crate) fn into_pruned(self) -> BTreeSet<Oid> {
        self.pruned
    }

    /// Look up a loaded entry that survived pruning.
    pub fn get(&self, id: &Oid) -> Option<&Entry> {
        self.graph.get(id).map(dag::Node::value)
    }
}

/// Walk the tips and their COB dependencies once, including all merge parents.
fn ancestors(graph: &Dag<Oid, Entry>, mut tips: Vec<Oid>) -> impl Iterator<Item = &Entry> {
    let mut visited = BTreeSet::new();
    std::iter::from_fn(move || {
        while let Some(id) = tips.pop() {
            if visited.insert(id)
                && let Some(node) = graph.get(&id)
            {
                tips.extend(node.outgoing().copied());
                return Some(node.value());
            }
        }
        None
    })
}

/// Only an author's public ref for this object can vouch for their changes.
/// Trust the supplied snapshot of local refs and refs verified at fetch time.
pub(crate) fn public_tips(
    refs: &object::Objects,
    typename: &TypeName,
    oid: &ObjectId,
) -> impl Iterator<Item = (crypto::PublicKey, Oid)> {
    let expected = format!("refs/cobs/{typename}/{oid}");
    refs.iter().filter_map(move |tip| {
        let name = tip.name.to_namespaced()?;
        if name.strip_namespace().as_str() != expected {
            return None;
        }
        Some((name.namespace().parse().ok()?, tip.target.id))
    })
}

/// A tree signature leaves the parents of a change unsigned.
#[derive(Default)]
struct TreeChanges {
    by_author: BTreeMap<crypto::PublicKey, BTreeSet<Oid>>,
}

impl TreeChanges {
    /// Return the author on their first tree-signed change only.
    fn record(&mut self, entry: &Entry) -> Option<crypto::PublicKey> {
        if entry.has_commit_signature() {
            return None;
        }
        let author = *entry.author();
        let ids = self.by_author.entry(author).or_default();
        let first = ids.is_empty();
        ids.insert(entry.id);
        first.then_some(author)
    }
}

/// Keep the graph intact until callers have inspected the changes that
/// would be pruned, including those underneath other unreachable changes.
pub(crate) struct Unpruned<'a> {
    address: Address<'a>,
    graph: Dag<Oid, Entry>,
    unreachable: BTreeMap<crypto::PublicKey, BTreeSet<Oid>>,
}

impl<'a> ChangeGraph<'a> {
    /// Check all authors against the same graph before pruning unreachable
    /// changes and their dependents. Report authors even if no graph remains.
    pub(crate) fn load<S>(
        storage: &S,
        refs: &object::Objects,
        typename: &'a TypeName,
        oid: &ObjectId,
    ) -> (Option<Self>, BTreeSet<crypto::PublicKey>)
    where
        S: change::Storage<
                ObjectId = Oid,
                Parent = Oid,
                PublicKey = crypto::PublicKey,
                Signature = crypto::Signature,
            >,
    {
        Self::load_unpruned(storage, refs, typename, oid).prune()
    }

    pub(crate) fn load_unpruned<S>(
        storage: &S,
        refs: &object::Objects,
        typename: &'a TypeName,
        oid: &ObjectId,
    ) -> Unpruned<'a>
    where
        S: change::Storage<
                ObjectId = Oid,
                Parent = Oid,
                PublicKey = crypto::PublicKey,
                Signature = crypto::Signature,
            >,
    {
        let address = Address::new(storage.repository_id(), typename, *oid);
        let mut changes = TreeChanges::default();
        let tips = refs.iter().map(|r| r.target.id);
        let graph = Self::load_raw(storage, address, tips, |entry| {
            changes.record(entry);
            None
        });
        Unpruned::new(address, graph, changes, public_tips(refs, typename, oid))
    }

    /// A restored tip can introduce further authors. Queue it just like a
    /// parent so all their changes are checked before pruning.
    pub(crate) fn load_with_restore<S>(
        storage: &S,
        refs: &object::Objects,
        typename: &'a TypeName,
        oid: &ObjectId,
        mut restore: impl FnMut(&crypto::PublicKey) -> Option<Oid>,
    ) -> (Option<Self>, BTreeSet<crypto::PublicKey>)
    where
        S: change::Storage<
                ObjectId = Oid,
                Parent = Oid,
                PublicKey = crypto::PublicKey,
                Signature = crypto::Signature,
            >,
    {
        let address = Address::new(storage.repository_id(), typename, *oid);
        let mut changes = TreeChanges::default();
        let tips = refs.iter().map(|r| r.target.id);
        let mut public = public_tips(refs, typename, oid).collect::<BTreeMap<_, _>>();
        let graph = Self::load_raw(storage, address, tips, |entry| {
            let author = changes.record(entry)?;
            if public.contains_key(&author) {
                return None;
            }
            let tip = restore(&author)?;
            public.insert(author, tip);
            Some(tip)
        });
        Unpruned::new(address, graph, changes, public).prune()
    }
}

impl<'a> Unpruned<'a> {
    fn new(
        address: Address<'a>,
        graph: Dag<Oid, Entry>,
        changes: TreeChanges,
        public: impl IntoIterator<Item = (crypto::PublicKey, Oid)>,
    ) -> Self {
        let mut pending = changes.by_author;

        for (author, tip) in public {
            if pending.is_empty() {
                break;
            }
            let Some(ids) = pending.get_mut(&author) else {
                continue;
            };
            for entry in ancestors(&graph, vec![tip]) {
                ids.remove(&entry.id);
                if ids.is_empty() {
                    pending.remove(&author);
                    break;
                }
            }
        }

        Self {
            address,
            graph,
            unreachable: pending,
        }
    }

    /// The tip that `author` published in `refs`, with the authors of the
    /// unreachable changes in its ancestry, if there are any. Pruning would
    /// leave this tip out of the evaluated history.
    pub(crate) fn pruned_tip(
        &self,
        refs: &object::Objects,
        author: &crypto::PublicKey,
    ) -> Option<(Oid, BTreeSet<crypto::PublicKey>)> {
        let (_, tip) = public_tips(refs, self.address.type_name, &self.address.id)
            .find(|(key, _)| key == author)?;
        let authors = self.unreachable_authors(tip);
        (!authors.is_empty()).then_some((tip, authors))
    }

    /// Only operations in this tip's ancestry can cause it to be pruned.
    fn unreachable_authors(&self, tip: Oid) -> BTreeSet<crypto::PublicKey> {
        if self.unreachable.is_empty() {
            return BTreeSet::new();
        }
        ancestors(&self.graph, vec![tip])
            .filter(|entry| {
                self.unreachable
                    .get(entry.author())
                    .is_some_and(|ids| ids.contains(&entry.id))
            })
            .map(|entry| *entry.author())
            .collect()
    }

    pub(crate) fn prune(self) -> (Option<ChangeGraph<'a>>, BTreeSet<crypto::PublicKey>) {
        let Self {
            address,
            mut graph,
            unreachable,
        } = self;
        for (author, ids) in &unreachable {
            for id in ids {
                log::warn!(target: "cob", "{address}: Change {id} is unreachable from its author's ref ({author})");
                graph.remove(id);
            }
        }
        let has_root = graph.sinks().next().is_some();
        let graph = has_root.then_some(ChangeGraph { address, graph });
        (graph, unreachable.into_keys().collect())
    }
}

impl<'a> ChangeGraph<'a> {
    /// A single covered change in the protected history makes a ref necessary.
    pub(crate) fn required_authors(
        storage: &impl crate::Store,
        typename: &TypeName,
        oid: &ObjectId,
        refs: &object::Objects,
        tips: &[Oid],
    ) -> BTreeSet<crypto::PublicKey> {
        if tips.is_empty() {
            return BTreeSet::new();
        }

        // A draft or incoming tip may have no corresponding public ref.
        let roots = refs.iter().map(|r| r.target.id).chain(tips.iter().copied());
        let address = Address::new(storage.repository_id(), typename, *oid);
        let graph = Self::load_raw(storage, address, roots, |_| None);
        let mut protected = TreeChanges::default();
        for entry in ancestors(&graph, tips.to_vec()) {
            protected.record(entry);
        }

        public_tips(refs, typename, oid)
            .filter_map(|(author, tip)| {
                let ids = protected.by_author.get(&author)?;
                ancestors(&graph, vec![tip])
                    .any(|entry| ids.contains(&entry.id))
                    .then_some(author)
            })
            .collect()
    }

    /// Load all COB dependencies before checking reachability or evaluating changes.
    fn load_raw<S>(
        storage: &S,
        address: Address<'_>,
        tips: impl Iterator<Item = Oid>,
        mut visit: impl FnMut(&Entry) -> Option<Oid>,
    ) -> Dag<Oid, Entry>
    where
        S: change::Storage<
                ObjectId = Oid,
                Parent = Oid,
                PublicKey = crypto::PublicKey,
                Signature = crypto::Signature,
            >,
    {
        let mut child_ids = Vec::from_iter(tips);
        log::debug!(target: "cob", "Loading {address}");
        log::trace!(target: "cob", "{address}: Loading from tips {child_ids:?}");

        let mut graph = Dag::new();
        let mut edges_to_add = Vec::new();

        while let Some(child_id) = child_ids.pop() {
            // Skip if we already processed this node.
            if graph.contains(&child_id) {
                continue;
            }

            match storage.load(child_id) {
                Ok(change) => {
                    if change.type_name() != address.type_name {
                        log::debug!(target: "cob", "{address}: Skipping {child_id} of unexpected type {}", change.type_name());
                        continue;
                    }
                    child_ids.extend(visit(&change));
                    for parent_id in &change.parents {
                        edges_to_add.push((child_id, *parent_id));
                        child_ids.push(*parent_id);
                        debug_assert_ne!(Some(*parent_id), change.resource);
                    }
                    graph.node(child_id, change);
                }
                Err(e) => {
                    log::warn!(
                        target: "cob",
                        "{address}: Unable to load change tree from commit {child_id}: {e}",
                    );
                }
            }
        }

        // Dag::edge assumes both endpoints exist, so add edges after loading the nodes.
        for (child_id, parent_id) in edges_to_add {
            if graph.contains(&parent_id) {
                graph.edge(child_id, parent_id);
            }
        }

        graph
    }

    /// Evaluate this graph with a fresh context.
    pub(crate) fn evaluate<S, T: Evaluate<S>>(
        self,
        store: &S,
    ) -> Result<CollaborativeObject<T>, EvaluateError> {
        self.evaluate_in(store, &mut T::Context::default())
    }

    /// Evaluate the entries whose signatures were verified during loading.
    pub(crate) fn evaluate_in<S, T: Evaluate<S>>(
        mut self,
        store: &S,
        context: &mut T::Context,
    ) -> Result<CollaborativeObject<T>, EvaluateError> {
        let address = self.address;
        let root_id = *address.id;
        let root = self
            .graph
            .get(&root_id)
            .ok_or(EvaluateError::MissingRoot(root_id))?;

        if !root.valid_signatures() {
            return Err(EvaluateError::Signature(root.id));
        }
        if !root.parents.is_empty() {
            return Err(EvaluateError::RootHasParents(root.id));
        }

        // Evaluate the root separately, since we can't have a COB without a valid root.
        // Then, traverse the graph starting from the root's dependents, building the
        // history DAG directly so only applied descendants of `root` form the history.
        let mut object = T::init_in(root.value(), store, context)
            .map_err(|e| EvaluateError::Init(Box::new(e)))?;
        let children = Vec::from_iter(root.incoming().copied());
        let manifest = root.manifest.clone();
        let mut history = Dag::singleton(root.id, root.value().clone());

        self.graph.prune_by(
            children,
            |id, entry, concurrent| {
                // Every COB parent must have been applied before the entry.
                if !entry.parents.iter().all(|p| history.contains(p)) {
                    log::debug!(
                        "{address}: Entry {} has a parent that was not applied.",
                        entry.id
                    );
                    return ControlFlow::Break(());
                }
                // Check the entry signatures are valid.
                if !entry.valid_signatures() {
                    log::debug!(
                        "{address}: Signature verification failed for entry {}.",
                        entry.id
                    );
                    return ControlFlow::Break(());
                }
                // Apply the entry to the state, and if there is an error, prune that branch.
                if let Err(err) = object.apply_in(
                    entry,
                    concurrent.map(|(k, n)| (k, n.value())),
                    store,
                    context,
                ) {
                    log::debug!(
                        "{address}: Application of entry {} returned error: {err}",
                        entry.id
                    );
                    return ControlFlow::Break(());
                }
                history.node(*id, entry.value().clone());
                for parent in entry.outgoing() {
                    history.edge(*id, *parent);
                }
                ControlFlow::Continue(())
            },
            Self::chronological,
        );

        Ok(CollaborativeObject {
            manifest,
            object,
            history: History::new(root_id, history),
            id: address.id,
        })
    }

    /// Get the tips of the collaborative object
    pub(crate) fn tips(&self) -> BTreeSet<Oid> {
        self.graph
            .sources()
            .map(|(_, change)| *change.id())
            .collect()
    }

    pub(crate) fn number_of_nodes(&self) -> usize {
        self.graph.len()
    }

    fn chronological(x: (&Oid, &Entry), y: (&Oid, &Entry)) -> Ordering {
        x.1.timestamp.cmp(&y.1.timestamp).then(x.0.cmp(y.0))
    }
}

#[cfg(all(test, feature = "git2"))]
#[allow(clippy::unwrap_used)]
mod test {
    use nonempty::NonEmpty;

    use super::*;
    use crate::change::{Storage as _, Template};
    use crate::object::{Commit, Objects, Reference, collaboration::get_from_objects};

    fn store(repo: &git2::Repository, parents: Vec<Oid>, message: &str) -> Entry {
        store_as(repo, parents, message, "com.example.foo")
    }

    fn store_as(
        repo: &git2::Repository,
        parents: Vec<Oid>,
        message: &str,
        typename: &str,
    ) -> Entry {
        repo.store(
            None,
            vec![],
            &crypto::SigningKey::mock(1),
            Template {
                type_name: typename.parse().unwrap(),
                tips: parents,
                message: message.to_owned(),
                embeds: vec![],
                contents: NonEmpty::new(message.as_bytes().to_vec()),
                version: Default::default(),
            },
        )
        .unwrap()
    }

    // Write a parent link without requiring the parent or its tree to be readable.
    // Re-sign the commit with the extra parent, keeping its tree signature.
    fn with_parent(repo: &git2::Repository, entry: &Entry, parent: Oid) -> Oid {
        let odb = repo.odb().unwrap();
        let object = odb.read(entry.id.into()).unwrap();
        let commit = std::str::from_utf8(object.data()).unwrap();
        let (tree, rest) = commit.split_once('\n').unwrap();
        let (headers, signatures) = rest.split_once("\ngpgsig ").unwrap();
        let (_, tree_signature) = signatures.split_once("\ngpgsig ").unwrap();
        let (_, body) = tree_signature.split_once("\n\n").unwrap();
        let headers = format!("{tree}\nparent {parent}\n{headers}");
        let signature = crypto::ExtendedSignature::try_sign(
            &crypto::SigningKey::mock(1),
            format!("{headers}\n\n{body}").as_bytes(),
        )
        .unwrap()
        .to_pem()
        .unwrap();
        let signature = signature.trim_end().replace('\n', "\n ");
        odb.write(
            git2::ObjectType::Commit,
            format!("{headers}\ngpgsig {signature}\ngpgsig {tree_signature}").as_bytes(),
        )
        .unwrap()
        .into()
    }

    fn unreadable_parents(repo: &git2::Repository, root: &Entry) -> Vec<Oid> {
        let missing = "1111111111111111111111111111111111111111".parse().unwrap();
        let sig = git2::Signature::now("test", "test@example.com").unwrap();
        let tree = repo.find_tree(root.revision.into()).unwrap();
        // A COB tree without the required signature is not a plain code commit.
        let unsigned = repo
            .commit(None, &sig, &sig, "unsigned", &tree, &[])
            .unwrap();
        let odb = repo.odb().unwrap();
        let object = odb.read(unsigned).unwrap();
        let commit = std::str::from_utf8(object.data()).unwrap();
        let (_, rest) = commit.split_once('\n').unwrap();
        let missing_tree = odb
            .write(
                git2::ObjectType::Commit,
                format!("tree {missing}\n{rest}").as_bytes(),
            )
            .unwrap();
        let mut builder = repo.treebuilder(Some(&tree)).unwrap();
        let invalid = repo.blob(b"invalid manifest").unwrap();
        builder.insert("manifest", invalid, 0o100644).unwrap();
        let tree = repo.find_tree(builder.write().unwrap()).unwrap();
        let malformed = repo
            .commit(None, &sig, &sig, "malformed", &tree, &[])
            .unwrap();

        vec![
            missing,
            missing_tree.into(),
            unsigned.into(),
            malformed.into(),
        ]
    }

    fn setup() -> (tempfile::TempDir, git2::Repository) {
        let dir = tempfile::tempdir().unwrap();
        let repo = git2::Repository::init(dir.path()).unwrap();
        let mut config = repo.config().unwrap();
        config.set_str("user.name", "test").unwrap();
        config.set_str("user.email", "test@example.com").unwrap();
        (dir, repo)
    }

    fn objects(entry: &Entry, root: Oid, tip: Oid) -> Objects {
        Objects::new(Reference {
            name: format!(
                "refs/namespaces/{}/refs/cobs/{}/{root}",
                entry.author(),
                entry.type_name()
            )
            .try_into()
            .unwrap(),
            target: Commit { id: tip },
        })
    }

    #[test]
    fn unreadable_parents_block_entries_and_their_descendants() {
        let (_dir, repo) = setup();
        let root = store(&repo, vec![], "root");
        for parent in unreadable_parents(&repo, &root) {
            let entry = store(&repo, vec![root.id], "child");
            let child = with_parent(&repo, &entry, parent);
            let descendant = store(&repo, vec![child], "descendant");
            let object = get_from_objects::<NonEmpty<Entry>, _>(
                &repo,
                root.type_name(),
                &root.id.into(),
                &objects(&root, root.id, descendant.id),
            )
            .unwrap()
            .unwrap();
            assert_eq!(object.history.len(), 1, "parent {parent}");
            assert_eq!(object.history.tips(), BTreeSet::from([root.id]));
        }
    }

    #[test]
    fn manifests_must_match_the_requested_type() {
        let (_dir, repo) = setup();
        let root = store(&repo, vec![], "root");
        let other = "com.example.bar".parse().unwrap();
        assert!(
            get_from_objects::<NonEmpty<Entry>, _>(
                &repo,
                &other,
                &root.id.into(),
                &objects(&root, root.id, root.id),
            )
            .unwrap()
            .is_none()
        );

        let wrong = store_as(&repo, vec![root.id], "wrong", "com.example.bar");
        let child = store(&repo, vec![root.id, wrong.id], "child");
        let get = |tip| {
            get_from_objects::<NonEmpty<Entry>, _>(
                &repo,
                root.type_name(),
                &root.id.into(),
                &objects(&root, root.id, tip),
            )
            .unwrap()
        };
        assert!(get(wrong.id).is_none());

        // The child also points directly to the root, but cannot apply
        // because its other parent has the wrong type.
        let object = get(child.id).unwrap();
        assert_eq!(object.history.tips(), BTreeSet::from([root.id]));
        assert_eq!(object.history.len(), 1);
    }

    #[test]
    fn unreadable_parents_cannot_turn_an_entry_into_a_root() {
        let (_dir, repo) = setup();
        let entry = store(&repo, vec![], "root");
        for parent in unreadable_parents(&repo, &entry) {
            let root = with_parent(&repo, &entry, parent);
            let result = get_from_objects::<NonEmpty<Entry>, _>(
                &repo,
                entry.type_name(),
                &root.into(),
                &objects(&entry, root, root),
            );
            assert!(result.is_err(), "parent {parent}");
        }
    }
}
