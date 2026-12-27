use fmt::{Component, RefString};

use radicle_git_ref_format::refname;

use crate::{ObjectId, TypeName, object, test::arbitrary::Invalid};

#[test]
fn cob_addresses() {
    use crate::Address;
    use radicle_core::RepoId;

    let rid: RepoId = "rad:z3gqcJUoA1n9HaHKufZs5FCSGazv5".parse().unwrap();
    let name: TypeName = "com.example.foo".parse().unwrap();
    let id: ObjectId = "e9cf5263ffffffffffffffffffffffffffffffff".parse().unwrap();

    assert_eq!(
        Address::new(rid, &name, id).to_string(),
        "rad:z3gqcJUoA1n9HaHKufZs5FCSGazv5/cob/com.example.foo/e9cf5263ffffffffffffffffffffffffffffffff"
    );
    assert_eq!(
        Address::collection(Some(rid), &name).to_string(),
        format!("{rid}/cob/{name}")
    );
    assert_eq!(
        Address::new(None, &name, id).to_string(),
        format!("{name}/{id}")
    );
    assert_eq!(Address::collection(None, &name).to_string(), name.as_str());
}

#[cfg(feature = "git2")]
mod git {
    use std::collections::BTreeSet;
    use std::ops::ControlFlow;
    use std::str::FromStr as _;

    use crypto::PublicKey;
    use crypto::Signer as _;
    use crypto::SigningKey;
    use metadata::author::{Author, Time};
    use metadata::commit::CommitData;
    use metadata::commit::headers::Headers;
    use metadata::commit::trailers::OwnedTrailer;
    use nonempty::{NonEmpty, nonempty};
    use oid::Oid;

    use crate::change::Storage as _;
    use crate::change::store::{FeatureLevel, Manifest, Template};
    use crate::signatures::{ExtendedSignature, Signatures};
    use crate::trailers::CommitTrailer;
    use crate::{
        Create, Entry, ObjectId, TypeName, Update, Updated, Version, create, get, list, update,
    };

    use crate::test;

    #[test]
    fn roundtrip() {
        let storage = test::Storage::new();
        let signer = SigningKey::mock(1);
        let terry = test::Person::new(&storage, "terry", signer.public_key().to_owned()).unwrap();
        let proj =
            test::Project::new(&storage, "discworld", signer.public_key().to_owned()).unwrap();
        let proj = test::RemoteProject {
            project: proj,
            person: terry,
        };
        let typename = "xyz.rad.issue".parse::<TypeName>().unwrap();
        let cob = create::<NonEmpty<Entry>, _>(
            &storage,
            &signer,
            Some(proj.project.content_id),
            vec![],
            signer.public_key(),
            Create {
                contents: nonempty!(Vec::new()),
                type_name: typename.clone(),
                message: "creating xyz.rad.issue".to_string(),
                embeds: vec![],
                version: Version::new(2).unwrap(),
            },
        )
        .unwrap();

        let expected = get(&storage, &typename, cob.id())
            .unwrap()
            .expect("BUG: cob was missing");

        assert_eq!(cob, expected);
    }

    #[test]
    fn list_cobs() {
        let storage = test::Storage::new();
        let signer = SigningKey::mock(1);
        let terry = test::Person::new(&storage, "terry", *signer.public_key()).unwrap();
        let proj = test::Project::new(&storage, "discworld", *signer.public_key()).unwrap();
        let proj = test::RemoteProject {
            project: proj,
            person: terry,
        };
        let typename = "xyz.rad.issue".parse::<TypeName>().unwrap();
        let issue_1 = create::<NonEmpty<Entry>, _>(
            &storage,
            &signer,
            Some(proj.project.content_id),
            vec![],
            signer.public_key(),
            Create {
                contents: nonempty!(b"issue 1".to_vec()),
                type_name: typename.clone(),
                message: "creating xyz.rad.issue".to_string(),
                embeds: vec![],
                version: Version::default(),
            },
        )
        .unwrap();

        let issue_2 = create(
            &storage,
            &signer,
            Some(proj.project.content_id),
            vec![],
            signer.public_key(),
            Create {
                contents: nonempty!(b"issue 2".to_vec()),
                type_name: typename.clone(),
                message: "commenting xyz.rad.issue".to_string(),
                embeds: vec![],
                version: Version::default(),
            },
        )
        .unwrap();

        let mut expected = list(&storage, &typename).unwrap();
        expected.sort_by(|x, y| x.id().cmp(y.id()));

        let mut actual = vec![issue_1, issue_2];
        actual.sort_by(|x, y| x.id().cmp(y.id()));

        assert_eq!(actual, expected);
    }

    #[test]
    fn update_cob() {
        let storage = test::Storage::new();
        let signer = SigningKey::mock(1);
        let terry = test::Person::new(&storage, "terry", *signer.public_key()).unwrap();
        let proj = test::Project::new(&storage, "discworld", *signer.public_key()).unwrap();
        let proj = test::RemoteProject {
            project: proj,
            person: terry,
        };
        let typename = "xyz.rad.issue".parse::<TypeName>().unwrap();
        let cob = create::<NonEmpty<Entry>, _>(
            &storage,
            &signer,
            Some(proj.project.content_id),
            vec![],
            signer.public_key(),
            Create {
                contents: nonempty!(Vec::new()),
                type_name: typename.clone(),
                message: "creating xyz.rad.issue".to_string(),
                embeds: vec![],
                version: Version::default(),
            },
        )
        .unwrap();

        let not_expected = get::<NonEmpty<Entry>, _>(&storage, &typename, cob.id())
            .unwrap()
            .expect("BUG: cob was missing");

        let Updated { object, .. } = update(
            &storage,
            &signer,
            Some(proj.project.content_id),
            vec![],
            signer.public_key(),
            Update {
                changes: nonempty!(b"issue 1".to_vec()),
                object_id: *cob.id(),
                type_name: typename.clone(),
                embeds: vec![],
                message: "commenting xyz.rad.issue".to_string(),
            },
        )
        .unwrap();

        let expected = get(&storage, &typename, object.id())
            .unwrap()
            .expect("BUG: cob was missing");

        assert_ne!(object, not_expected);
        assert_eq!(object, expected, "{object:#?} {expected:#?}");
    }

    #[test]
    fn traverse_cobs() {
        let storage = test::Storage::new();
        let neil_signer = SigningKey::mock(2);
        let neil = test::Person::new(&storage, "gaiman", *neil_signer.public_key()).unwrap();
        let terry_signer = SigningKey::mock(1);
        let terry = test::Person::new(&storage, "pratchett", *terry_signer.public_key()).unwrap();
        let proj = test::Project::new(&storage, "discworld", *terry_signer.public_key()).unwrap();
        let terry_proj = test::RemoteProject {
            project: proj.clone(),
            person: terry,
        };
        let neil_proj = test::RemoteProject {
            project: proj,
            person: neil,
        };
        let typename = "xyz.rad.issue".parse::<TypeName>().unwrap();
        let cob = create::<NonEmpty<Entry>, _>(
            &storage,
            &terry_signer,
            Some(terry_proj.project.content_id),
            vec![],
            terry_signer.public_key(),
            Create {
                contents: nonempty!(b"issue 1".to_vec()),
                type_name: typename.clone(),
                message: "creating xyz.rad.issue".to_string(),
                embeds: vec![],
                version: Version::new(2).unwrap(),
            },
        )
        .unwrap();
        copy_to(
            storage.as_raw(),
            terry_signer.public_key(),
            &neil_proj,
            &typename,
            *cob.id(),
        )
        .unwrap();

        let Updated { object, .. } = update::<NonEmpty<Entry>, _>(
            &storage,
            &neil_signer,
            Some(neil_proj.project.content_id),
            vec![],
            neil_signer.public_key(),
            Update {
                changes: nonempty!(b"issue 2".to_vec()),
                object_id: *cob.id(),
                type_name: typename,
                embeds: vec![],
                message: "commenting on xyz.rad.issue".to_string(),
            },
        )
        .unwrap();

        assert_eq!(object.manifest.version, Version::new(2).unwrap());
        for entry in &object.object {
            use crate::change::Storage as _;
            let stored = storage.load(entry.id).unwrap();
            assert_eq!(stored.manifest, object.manifest);
        }

        let root = object.history.root().id;
        // traverse over the history and filter by changes that were only authorized by terry
        let contents = object
            .history()
            .traverse(Vec::new(), &[root], |mut acc, _, entry| {
                if entry.author() == terry_signer.public_key() {
                    acc.push(entry.contents().head.clone());
                }
                ControlFlow::Continue(acc)
            });

        assert_eq!(contents, vec![b"issue 1".to_vec()]);

        // traverse over the history and filter by changes that were only authorized by neil
        let contents = object
            .history()
            .traverse(Vec::new(), &[root], |mut acc, _, entry| {
                acc.push(entry.contents().head.clone());
                ControlFlow::Continue(acc)
            });

        assert_eq!(contents, vec![b"issue 1".to_vec(), b"issue 2".to_vec()]);
    }

    struct Fixture {
        storage: test::Storage,
        signer: SigningKey,
        resource: Oid,
        typename: TypeName,
    }

    impl Fixture {
        fn create(&self, contents: &[u8]) -> ObjectId {
            *create::<NonEmpty<Entry>, _>(
                &self.storage,
                &self.signer,
                Some(self.resource),
                vec![],
                self.signer.public_key(),
                Create {
                    contents: nonempty!(contents.to_vec()),
                    type_name: self.typename.clone(),
                    message: "creating com.example.foo".to_string(),
                    embeds: vec![],
                    version: Version::default(),
                },
            )
            .unwrap()
            .id()
        }

        fn update(&self, object: ObjectId, contents: &[u8]) -> Oid {
            self.try_update(object, contents).unwrap().head
        }

        fn try_update(
            &self,
            object: ObjectId,
            contents: &[u8],
        ) -> Result<Updated<NonEmpty<Entry>>, crate::object::collaboration::error::Update> {
            update::<NonEmpty<Entry>, _>(
                &self.storage,
                &self.signer,
                Some(self.resource),
                vec![],
                self.signer.public_key(),
                Update {
                    changes: nonempty!(contents.to_vec()),
                    object_id: object,
                    type_name: self.typename.clone(),
                    embeds: vec![],
                    message: "updating com.example.foo".to_string(),
                },
            )
        }

        fn store_dual_as(&self, signer: &SigningKey, tips: Vec<Oid>, contents: &[u8]) -> Entry {
            self.storage
                .store(
                    Some(self.resource),
                    vec![],
                    signer,
                    Template {
                        version: Version::default(),
                        type_name: self.typename.clone(),
                        tips,
                        message: "com.example.foo".to_string(),
                        embeds: vec![],
                        contents: nonempty!(contents.to_vec()),
                    },
                )
                .unwrap()
        }

        fn store_tree_only_as(
            &self,
            signer: &SigningKey,
            tips: Vec<Oid>,
            contents: &[u8],
            timestamp: i64,
        ) -> Entry {
            let repo = self.storage.as_raw();
            let manifest = Manifest::new(self.typename.clone(), Version::default());
            let mut root = repo.treebuilder(None).unwrap();
            let manifest_oid = repo.blob(&serde_json::to_vec(&manifest).unwrap()).unwrap();
            root.insert("manifest", manifest_oid, git2::FileMode::Blob.into())
                .unwrap();
            let op_oid = repo.blob(contents).unwrap();
            root.insert("0", op_oid, git2::FileMode::Blob.into())
                .unwrap();
            let tree_oid = root.write().unwrap();

            let tree_sig = ExtendedSignature::try_sign(signer, tree_oid.as_bytes()).unwrap();
            let mut headers = Headers::new();
            headers.push("gpgsig", tree_sig.to_pem().unwrap().as_str());

            let author = Author {
                name: "Alice".to_string(),
                email: "alice@example.com".to_string(),
                time: Time::new(timestamp, 0),
            };
            let parents: Vec<git2::Oid> = tips
                .iter()
                .copied()
                .chain(Some(self.resource))
                .map(git2::Oid::from)
                .collect();
            let trailers: Vec<OwnedTrailer> = vec![CommitTrailer::Resource(self.resource).into()];
            let commit = CommitData::new(
                tree_oid,
                parents,
                author.clone(),
                author,
                headers,
                "legacy com.example.foo".to_string(),
                trailers,
            );
            let oid = self.write_raw_commit(&commit.to_string());
            self.storage.load(oid).unwrap()
        }

        fn publish(&self, object: ObjectId, entry: Oid) {
            self.publish_as(self.signer.public_key(), object, entry)
        }

        fn publish_as(&self, who: &PublicKey, object: ObjectId, entry: Oid) {
            crate::object::Storage::update(&self.storage, who, &self.typename, &object, &entry)
                .unwrap();
        }

        fn entries(&self, object: ObjectId) -> Vec<Oid> {
            get::<NonEmpty<Entry>, _>(&self.storage, &self.typename, &object)
                .unwrap()
                .expect("BUG: cob was missing")
                .object
                .iter()
                .map(|e| e.id)
                .collect()
        }

        fn raw_commit(&self, oid: Oid) -> String {
            let odb = self.storage.as_raw().odb().unwrap();
            let obj = odb.read(oid.into()).unwrap();
            std::str::from_utf8(obj.data()).unwrap().to_owned()
        }

        fn write_raw_commit(&self, data: &str) -> Oid {
            let odb = self.storage.as_raw().odb().unwrap();
            Oid::from(
                odb.write(git2::ObjectType::Commit, data.as_bytes())
                    .unwrap(),
            )
        }

        fn new() -> Self {
            let signer = SigningKey::mock(1);
            let storage = test::Storage::new();
            test::Person::new(&storage, "alice", *signer.public_key()).unwrap();
            let proj = test::Project::new(&storage, "discworld", *signer.public_key()).unwrap();

            Self {
                storage,
                signer,
                resource: proj.content_id,
                typename: "com.example.foo".parse::<TypeName>().unwrap(),
            }
        }
    }

    fn header_block(commit: &str, name: &str) -> String {
        let (header, _) = commit.split_once("\n\n").unwrap();
        let mut block = String::new();
        let mut inside = false;
        for line in header.lines() {
            if !line.starts_with(' ') {
                inside = line.starts_with(&format!("{name} "));
            }
            if inside {
                block.push_str(line);
                block.push('\n');
            }
        }
        assert!(!block.is_empty(), "no `{name}` header in commit");
        block
    }

    fn signature_blocks(commit: &str) -> (String, String) {
        let blocks = header_block(commit, "gpgsig");
        let starts = blocks
            .match_indices("\ngpgsig ")
            .map(|(i, _)| i + 1)
            .collect::<Vec<_>>();
        let [start] = starts.as_slice() else {
            panic!("expected two signature blocks in commit");
        };
        let (commit_block, tree_block) = blocks.split_at(*start);
        (commit_block.to_owned(), tree_block.to_owned())
    }

    #[test]
    fn entry_is_signed_over_tree_and_commit() {
        let f = Fixture::new();
        let object = f.create(b"issue");
        let entry = f.storage.load(*object).unwrap();
        let commit = f.raw_commit(*object);

        assert_eq!(entry.feature_level(), FeatureLevel::Commit);
        assert!(entry.has_commit_signature());
        assert!(entry.has_tree_signature());
        assert!(entry.valid_signatures());

        // The tree signature comes last, where older readers look for it.
        let (commit_block, tree_block) = signature_blocks(&commit);
        assert!(commit.contains(&format!("\n{commit_block}{tree_block}")));
    }

    #[test]
    fn signatures_of_a_dual_entry_keep_the_tree_signature() {
        let f = Fixture::new();
        let object = f.create(b"issue");
        let entry = f.storage.load(*object).unwrap();
        let commit = f.raw_commit(*object);
        let commit = CommitData::<Oid, Oid>::from_str(&commit).unwrap();
        let signatures = Signatures::try_from(&commit).unwrap();

        assert_eq!(
            signatures.into_iter().collect::<Vec<_>>(),
            vec![(*entry.author(), *entry.signature.tree_signature().unwrap())]
        );
    }

    #[test]
    fn dual_entry_with_edited_message_is_rejected() {
        let f = Fixture::new();
        let mallory = SigningKey::mock(2);
        let object = f.create(b"issue");
        let head = f.update(object, b"comment");
        let commit = f.raw_commit(head);
        let edited = commit.replace("updating com.example.foo", "closing com.example.foo");
        assert_ne!(commit, edited);
        let forged = f.write_raw_commit(&edited);
        f.publish_as(mallory.public_key(), object, forged);

        // Editing the commit message invalidates the commit signature on a
        // 2-signature entry, which is rejected at load time.
        assert!(matches!(
            f.storage.load(forged),
            Err(crate::backend::git::change::error::Load::InvalidSignature(id, _)) if id == forged
        ));
        assert_eq!(f.entries(object), vec![*object, head]);
    }

    #[test]
    fn auto_restore_attempts_each_missing_namespace_once() {
        use crate::change_graph::ChangeGraph;
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let first = f.store_tree_only_as(&bob, vec![root.id], b"first", 200);
        let second = f.store_tree_only_as(&bob, vec![first.id], b"second", 300);
        f.publish(object, second.id);
        let refs = f.storage.objects(&f.typename, &object).unwrap();

        for (target, count) in [(None, 1), (Some(first.id), 2), (Some(second.id), 3)] {
            let mut attempts = Vec::new();
            let (graph, missing) =
                ChangeGraph::load_with_restore(&f.storage, &refs, &f.typename, &object, |author| {
                    attempts.push(*author);
                    target
                });
            assert_eq!(attempts, [*bob.public_key()]);
            assert_eq!(graph.unwrap().number_of_nodes(), count);
            assert_eq!(missing.contains(bob.public_key()), count < 3);
        }
    }

    #[test]
    fn pruned_entries_include_dependents() {
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let carol = SigningKey::mock(3);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let first = f.store_tree_only_as(&bob, vec![root.id], b"first", 200);
        let second = f.store_tree_only_as(&f.signer, vec![first.id], b"second", 300);
        let pruned = || {
            let refs = f.storage.objects(&f.typename, &object).unwrap();
            crate::info::pruned_entries(&f.storage, &refs, &f.typename, &object)
        };

        f.publish_as(carol.public_key(), object, second.id);
        assert_eq!(pruned(), BTreeSet::from([root.id, first.id, second.id]));

        // Alice covers her own entries, but the second depends on Bob's.
        f.publish(object, second.id);
        let refs = f.storage.objects(&f.typename, &object).unwrap();
        let entries = crate::info::Entries::load(&f.storage, &refs, &f.typename, &object);
        assert_eq!(entries.pruned(), &BTreeSet::from([first.id, second.id]));
        assert_eq!(entries.get(&root.id), Some(&root));
        assert!(entries.get(&first.id).is_none());
        assert!(entries.get(&second.id).is_none());

        f.publish_as(bob.public_key(), object, first.id);
        assert!(pruned().is_empty());
    }

    #[test]
    fn load_reports_all_unreachable_authors() {
        use crate::change_graph::ChangeGraph;
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let carol = SigningKey::mock(3);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let first = f.store_tree_only_as(&bob, vec![root.id], b"first", 200);
        let second = f.store_tree_only_as(&bob, vec![first.id], b"second", 300);
        f.publish_as(carol.public_key(), object, second.id);

        let load = || {
            let refs = f.storage.objects(&f.typename, &object).unwrap();
            ChangeGraph::load(&f.storage, &refs, &f.typename, &object)
        };
        let (graph, authors) = load();
        assert!(graph.is_none());
        assert_eq!(
            authors,
            BTreeSet::from([*f.signer.public_key(), *bob.public_key()])
        );
        assert_eq!(
            crate::info::unreachable_authors(&f.storage, &f.typename, &object).unwrap(),
            authors
        );
        let pruned =
            crate::get_with_reachability::<NonEmpty<Entry>, _>(&f.storage, &f.typename, &object)
                .unwrap();
        assert!(pruned.object.is_none());
        assert_eq!(pruned.unreachable_authors, authors);
        let reachability = || {
            let refs = f.storage.objects(&f.typename, &object).unwrap();
            crate::info::reachability(&f.storage, &f.typename, &object, &refs)
        };
        assert_eq!(reachability(), pruned.map(|_| ()));

        f.publish(object, root.id);
        let (graph, authors) = load();
        assert_eq!(graph.unwrap().number_of_nodes(), 1);
        assert_eq!(authors, BTreeSet::from([*bob.public_key()]));

        let loaded =
            crate::get_with_reachability::<NonEmpty<Entry>, _>(&f.storage, &f.typename, &object)
                .unwrap();
        assert_eq!(loaded.unreachable_authors, authors);
        assert_eq!(loaded.object.as_ref().unwrap().object.len(), 1);
        assert_eq!(reachability(), loaded.map(|_| ()));

        let other = f.store_tree_only_as(&f.signer, vec![], b"other", 400);
        f.publish(other.id.into(), other.id);
        let listed = crate::list_with_reachability::<NonEmpty<Entry>, _>(&f.storage, &f.typename)
            .unwrap()
            .into_iter()
            .map(|loaded| (loaded.id, loaded.unreachable_authors))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            listed,
            std::collections::BTreeMap::from([
                (object, authors),
                (ObjectId::from(other.id), BTreeSet::new()),
            ])
        );

        f.publish_as(bob.public_key(), object, second.id);
        let (graph, authors) = load();
        assert_eq!(graph.unwrap().number_of_nodes(), 3);
        assert!(authors.is_empty());
    }

    #[test]
    fn one_author_can_be_both_required_and_unreachable() {
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let reply = f.store_tree_only_as(&f.signer, vec![root.id], b"reply", 200);
        f.publish(object, root.id);
        f.publish_as(bob.public_key(), object, reply.id);

        let refs = f.storage.objects(&f.typename, &object).unwrap();
        let author = *f.signer.public_key();
        assert_eq!(
            crate::info::unreachable_authors(&f.storage, &f.typename, &object).unwrap(),
            BTreeSet::from([author])
        );
        assert_eq!(
            crate::info::required_authors(&f.storage, &f.typename, &object, &refs, &[reply.id]),
            BTreeSet::from([author])
        );
    }

    #[test]
    fn required_authors_depend_on_the_reachable_operations() {
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let carol = SigningKey::mock(3);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let left = f.store_tree_only_as(&bob, vec![root.id], b"left", 200);
        let right = f.store_tree_only_as(&carol, vec![root.id], b"right", 300);
        let merge = f.store_tree_only_as(&f.signer, vec![left.id, right.id], b"merge", 400);
        let other = f.store_tree_only_as(&bob, vec![root.id], b"other", 500);
        f.publish_as(carol.public_key(), object, right.id);
        f.publish_as(bob.public_key(), object, other.id);

        let required = |tips: &[Oid]| {
            let refs = f.storage.objects(&f.typename, &object).unwrap();
            crate::info::required_authors(&f.storage, &f.typename, &object, &refs, tips)
        };
        assert!(required(&[]).is_empty());
        // The incoming merge is not yet published.
        assert_eq!(required(&[merge.id]), BTreeSet::from([*carol.public_key()]));
        f.publish(object, merge.id);
        // Bob's public tip covers a concurrent operation, not the one we merged.
        let mut expected = BTreeSet::from([*f.signer.public_key(), *carol.public_key()]);
        assert_eq!(required(&[merge.id]), expected);

        f.publish_as(bob.public_key(), object, left.id);
        expected.insert(*bob.public_key());
        assert_eq!(required(&[merge.id]), expected);
    }

    #[test]
    fn only_supplied_public_tips_establish_reachability() {
        use crate::change_graph::ChangeGraph;
        use crate::object::{Commit, Reference};

        let f = Fixture::new();
        let author = f.signer.public_key();
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);

        // The public ref exists on disk, but the caller only supplied a draft.
        let draft = Reference {
            name: format!(
                "refs/namespaces/{author}/refs/drafts/cobs/{}/{object}",
                f.typename
            )
            .try_into()
            .unwrap(),
            target: Commit { id: root.id },
        };
        let refs = crate::object::Objects::new(draft);
        let (graph, authors) = ChangeGraph::load(&f.storage, &refs, &f.typename, &object);
        assert!(graph.is_none());
        assert_eq!(authors, BTreeSet::from([*author]));
        assert!(
            crate::info::required_authors(&f.storage, &f.typename, &object, &refs, &[root.id])
                .is_empty()
        );
    }

    #[test]
    fn tree_only_entries_are_kept_before_a_dual_entry() {
        let f = Fixture::new();
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);
        let legacy = f.store_tree_only_as(&f.signer, vec![root.id], b"comment", 200);
        f.publish(object, legacy.id);
        let current = f.update(object, b"close");

        assert_eq!(root.feature_level(), FeatureLevel::Tree);
        assert!(root.valid_signatures());
        assert_eq!(legacy.feature_level(), FeatureLevel::Tree);
        assert!(legacy.valid_signatures());
        assert_eq!(f.entries(object), vec![root.id, legacy.id, current]);
    }

    #[test]
    fn legacy_peer_can_reply_to_a_dual_entry() {
        let f = Fixture::new();
        let legacy_peer = SigningKey::mock(3);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);
        let current = f.update(object, b"comment");

        let peer_reply = f.store_tree_only_as(&legacy_peer, vec![current], b"reply", 9_999_999_999);
        f.publish_as(legacy_peer.public_key(), object, peer_reply.id);

        assert_eq!(f.entries(object), vec![root.id, current, peer_reply.id]);
    }

    #[test]
    fn both_authors_can_publish_tree_only_replies_to_a_dual_entry() {
        let f = Fixture::new();
        let contributor = SigningKey::mock(2);
        let legacy_peer = SigningKey::mock(3);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);

        let dual_contrib = f.store_dual_as(&contributor, vec![root.id], b"comment");
        let reply =
            f.store_tree_only_as(&contributor, vec![dual_contrib.id], b"reply", 9_999_999_998);
        f.publish_as(contributor.public_key(), object, reply.id);

        let peer_tree = f.store_tree_only_as(
            &legacy_peer,
            vec![dual_contrib.id],
            b"peer-tree",
            9_999_999_999,
        );
        f.publish_as(legacy_peer.public_key(), object, peer_tree.id);

        assert_eq!(
            f.entries(object),
            vec![root.id, dual_contrib.id, reply.id, peer_tree.id]
        );
    }

    #[test]
    fn invalid_dual_signature_combinations_are_rejected() {
        let f = Fixture::new();
        let mallory = SigningKey::mock(2);
        let object = f.create(b"issue");
        let head = f.update(object, b"comment");
        let commit = f.raw_commit(head);
        let (commit_block, tree_block) = signature_blocks(&commit);

        let variants = [
            (
                "modified message whitespace",
                commit.replacen("\n\nupdating", "\n\n updating", 1),
            ),
            (
                "2x tree signature blocks",
                commit.replacen(
                    &format!("{commit_block}{tree_block}"),
                    &format!("{tree_block}{tree_block}"),
                    1,
                ),
            ),
            (
                "2x commit signature blocks",
                commit.replacen(
                    &format!("{commit_block}{tree_block}"),
                    &format!("{commit_block}{commit_block}"),
                    1,
                ),
            ),
        ];

        for (name, forged_raw) in variants {
            let forged = f.write_raw_commit(&forged_raw);
            assert!(
                matches!(
                    f.storage.load(forged),
                    Err(crate::backend::git::change::error::Load::InvalidSignature(id, _)) if id == forged
                ),
                "{name}: must be rejected at load time"
            );
            f.publish_as(mallory.public_key(), object, forged);
        }

        assert_eq!(f.entries(object), vec![*object, head]);
    }

    #[test]
    fn dual_signatures_cannot_be_removed_reordered_or_extended() {
        let f = Fixture::new();
        let object = f.create(b"issue");
        let head = f.update(object, b"comment");
        let commit = f.raw_commit(head);
        let (commit_sig, tree_sig) = signature_blocks(&commit);
        let extra = ExtendedSignature::try_sign(&SigningKey::mock(99), b"external").unwrap();
        let pem = extra.to_pem().unwrap();
        let extra_sig = format!("gpgsig {}\n", pem.trim_end().replace('\n', "\n "));
        let peer = SigningKey::mock(3);
        for signatures in [
            commit_sig.clone(),
            tree_sig.clone(),
            format!("{tree_sig}{commit_sig}"),
            format!("{commit_sig}{tree_sig}{extra_sig}"),
        ] {
            let raw = commit.replacen(&format!("{commit_sig}{tree_sig}"), &signatures, 1);
            let copy = f.write_raw_commit(&raw);
            assert_ne!(copy, head);
            assert!(f.storage.load(copy).is_err());
            f.publish_as(peer.public_key(), object, copy);
            assert_eq!(f.entries(object), vec![*object, head]);
        }
    }

    #[test]
    fn signed_merge_cannot_replay_copies_with_extra_headers() {
        let f = Fixture::new();
        let object = f.create(b"issue");
        let head = f.update(object, b"comment");
        let commit = f.raw_commit(head);
        let (header, body) = commit.split_once("\n\n").unwrap();
        let copies = ["junk-1", "junk-2"].map(|value| {
            let copy = f.write_raw_commit(&format!("{header}\ngpgsig {value}\n\n{body}"));
            assert_ne!(copy, head);
            assert!(f.storage.load(copy).is_err());
            copy
        });
        let mallory = SigningKey::mock(3);
        let merge = f.store_dual_as(&mallory, copies.to_vec(), b"comment");
        assert!(f.storage.load(merge.id).is_ok());
        f.publish_as(mallory.public_key(), object, merge.id);
        assert_eq!(f.entries(object), vec![*object, head]);
    }

    #[test]
    fn dual_signed_changes_need_no_author_ref() {
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let object = f.create(b"issue");
        let reply = f.store_dual_as(&bob, vec![*object], b"reply");
        f.publish(object, reply.id);

        // Only the founder publishes Bob's reply. Neither operation
        // depends on its author's ref for reachability.
        let refs = f.storage.objects(&f.typename, &object).unwrap();
        assert!(
            crate::info::unreachable_authors(&f.storage, &f.typename, &object)
                .unwrap()
                .is_empty()
        );
        assert!(
            crate::info::required_authors(&f.storage, &f.typename, &object, &refs, &[reply.id])
                .is_empty()
        );
    }

    #[test]
    fn update_preserves_our_pruned_tip_and_reports_only_its_missing_authors() {
        use crate::object::Storage as _;
        use crate::object::collaboration::error;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let carol = SigningKey::mock(3);
        let eve = SigningKey::mock(4);
        let object = f.create(b"issue");
        let first = f.store_tree_only_as(&bob, vec![*object], b"first", 100);
        let second = f.store_tree_only_as(&carol, vec![first.id], b"second", 200);
        let third = f.store_tree_only_as(&bob, vec![second.id], b"third", 300);
        let left = f.store_dual_as(&f.signer, vec![*object], b"left");
        let tip = f.store_dual_as(&f.signer, vec![left.id, third.id], b"reply");
        f.publish(object, tip.id);

        // Eve's unreachable change is on a different branch.
        let other = f.store_tree_only_as(&eve, vec![*object], b"other", 400);
        f.publish_as(SigningKey::mock(5).public_key(), object, other.id);
        let refs = f.storage.objects(&f.typename, &object).unwrap();
        let blocking = crate::info::blocking_authors(
            &f.storage,
            &refs,
            &f.typename,
            &object,
            f.signer.public_key(),
        );
        let err = f.try_update(object, b"update").unwrap_err();
        let error::Update::PrunedTip {
            object: id,
            tip: old,
            authors,
        } = err
        else {
            panic!("unexpected error: {err}");
        };
        assert_eq!(id, object);
        assert_eq!(old, tip.id);
        assert_eq!(
            authors,
            BTreeSet::from([*bob.public_key(), *carol.public_key()])
        );
        assert_eq!(blocking, authors);

        // Once both refs are present the update must build on our old tip,
        // even though Eve's change is still unreachable.
        f.publish_as(bob.public_key(), object, third.id);
        f.publish_as(carol.public_key(), object, second.id);
        let refs = f.storage.objects(&f.typename, &object).unwrap();
        assert!(
            crate::info::blocking_authors(
                &f.storage,
                &refs,
                &f.typename,
                &object,
                f.signer.public_key(),
            )
            .is_empty()
        );
        let updated = f.try_update(object, b"update").unwrap();
        assert_eq!(updated.parents, vec![tip.id]);
        assert_eq!(
            updated.unreachable_authors,
            BTreeSet::from([*eve.public_key()])
        );
    }

    #[test]
    fn update_reports_a_pruned_tip_even_when_the_root_is_pruned() {
        use crate::object::collaboration::error;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let root = f.store_tree_only_as(&bob, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let reply = f.store_dual_as(&f.signer, vec![root.id], b"reply");
        f.publish(object, reply.id);

        assert!(matches!(
            f.try_update(object, b"update"),
            Err(error::Update::PrunedTip { tip, authors, .. })
                if tip == reply.id && authors == BTreeSet::from([*bob.public_key()])
        ));
    }

    #[test]
    fn pruned_merge_still_establishes_reachability_for_its_other_parent() {
        use crate::change_graph::ChangeGraph;
        use crate::object::Storage as _;

        let f = Fixture::new();
        let bob = SigningKey::mock(2);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        let left = f.store_tree_only_as(&f.signer, vec![root.id], b"left", 200);
        let right = f.store_tree_only_as(&bob, vec![root.id], b"right", 300);
        let merge = f.store_dual_as(&f.signer, vec![left.id, right.id], b"merge");
        f.publish(object, merge.id);

        // Without Bob's ref, pruning removes the right branch and the merge.
        // Our ref still covers the left branch through that merge.
        let refs = f.storage.objects(&f.typename, &object).unwrap();
        let (graph, authors) = ChangeGraph::load(&f.storage, &refs, &f.typename, &object);
        assert_eq!(authors, BTreeSet::from([*bob.public_key()]));
        assert_eq!(graph.unwrap().tips(), BTreeSet::from([left.id]));
    }

    #[test]
    fn commit_signature_does_not_replace_the_authors_ref() {
        let f = Fixture::new();
        let other = SigningKey::mock(2);
        let object = f.create(b"issue");
        let legacy = f.store_tree_only_as(&f.signer, vec![*object], b"reply", 100);
        let dual = f.store_dual_as(&f.signer, vec![legacy.id], b"close");

        // Both entries are signed by the author, but only another peer
        // publishes the branch. The author's own tip is still the root.
        f.publish_as(other.public_key(), object, dual.id);
        assert_eq!(f.entries(object), vec![*object]);

        f.publish(object, dual.id);
        assert_eq!(f.entries(object), vec![*object, legacy.id, dual.id]);
    }

    #[test]
    fn tree_only_sibling_outside_the_authors_history_is_dropped() {
        let f = Fixture::new();
        let mallory = SigningKey::mock(2);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);
        let current = f.update(object, b"comment");

        // Mallory replays a tree-only entry signed by `f.signer` as a sibling on
        // `root` with a backdated timestamp (101). Only Mallory publishes it.
        let replayed = f.store_tree_only_as(&f.signer, vec![root.id], b"close", 101);
        f.publish_as(mallory.public_key(), object, replayed.id);

        assert_eq!(f.entries(object), vec![root.id, current]);
    }

    #[test]
    fn replayed_author_tree_entry_with_other_dual_entry_on_top_is_dropped() {
        let f = Fixture::new();
        let mallory = SigningKey::mock(2);
        let root = f.store_tree_only_as(&f.signer, vec![], b"issue", 100);
        let object = ObjectId::from(root.id);
        f.publish(object, root.id);
        let current = f.update(object, b"comment");

        // Mallory replays a tree-only entry signed by `f.signer` and puts her own
        // dual-signed entry on top. The author's tip still excludes the replay.
        let replayed = f.store_tree_only_as(&f.signer, vec![root.id], b"close", 9_999_999_999);
        let comment = f.store_dual_as(&mallory, vec![replayed.id], b"comment");
        f.publish_as(mallory.public_key(), object, comment.id);

        assert_eq!(f.entries(object), vec![root.id, current]);
    }

    #[test]
    fn unloadable_parent_does_not_disable_reachability_checks() {
        let f = Fixture::new();
        let mallory = SigningKey::mock(2);
        let object = f.create(b"issue");

        // Construct an unloadable commit by duplicating its gpgsig header past MAX_SIGNATURES.
        let raw = f.raw_commit(*object);
        let (block, _) = signature_blocks(&raw);
        let repeated = block.repeat(10);
        let unloadable_raw = raw.replacen(&block, &repeated, 1);
        let unloadable = f.write_raw_commit(&unloadable_raw);
        assert!(matches!(
            f.storage.load(unloadable),
            Err(crate::backend::git::change::error::Load::TooManySignatures(
                _
            ))
        ));

        let comment = f.store_dual_as(&mallory, vec![*object, unloadable], b"comment");
        f.publish_as(mallory.public_key(), object, comment.id);
        let close = f.update(object, b"close");

        let replayed = f.store_tree_only_as(&f.signer, vec![*object], b"close", 101);
        f.publish_as(mallory.public_key(), object, replayed.id);

        let ids = f.entries(object);
        assert!(ids.contains(&close));
        assert!(
            !ids.contains(&replayed.id),
            "replayed tree-only entry was kept: {ids:?}"
        );
    }

    #[test]
    fn backdated_replayed_tree_sibling_does_not_prune_valid_dual_branch() {
        #[derive(Debug)]
        struct ExclusiveChild {
            root: Oid,
            chosen_child: Option<Oid>,
            entries: Vec<Oid>,
        }

        #[derive(Debug, thiserror::Error)]
        #[error("exclusive child already chosen")]
        struct ConflictError;

        impl<R> crate::Evaluate<R> for ExclusiveChild {
            type Error = ConflictError;
            type Context = ();

            fn init_in(
                entry: &Entry,
                _store: &R,
                _context: &mut Self::Context,
            ) -> Result<Self, Self::Error> {
                Ok(Self {
                    root: entry.id,
                    chosen_child: None,
                    entries: vec![entry.id],
                })
            }

            fn apply_in<'a, I: Iterator<Item = (&'a Oid, &'a Entry)>>(
                &mut self,
                entry: &Entry,
                _concurrent: I,
                _store: &R,
                _context: &mut Self::Context,
            ) -> Result<(), Self::Error> {
                if entry.parents == vec![self.root] {
                    if self.chosen_child.is_some() {
                        return Err(ConflictError);
                    }
                    self.chosen_child = Some(entry.id);
                }
                self.entries.push(entry.id);
                Ok(())
            }
        }

        let f = Fixture::new();
        let mallory = SigningKey::mock(2);

        // Root is Dual-signed by `f.signer`, followed by a legitimate Dual child.
        let object = f.create(b"root");
        let valid_dual_child = f.update(object, b"legit-dual-child");

        // Mallory replays a Tree-only entry by `f.signer` on `*object` with a
        // backdated timestamp (1) that would make it the first child chosen.
        let backdated_tree_replay = f.store_tree_only_as(&f.signer, vec![*object], b"replay", 1);
        f.publish_as(mallory.public_key(), object, backdated_tree_replay.id);

        let cob = get::<ExclusiveChild, _>(&f.storage, &f.typename, &object)
            .unwrap()
            .unwrap();
        assert_eq!(
            cob.object().entries,
            vec![*object, valid_dual_child],
            "backdated Tree replay must not destructively prune legitimate Dual sibling"
        );
        assert!(cob.history().tips().contains(&valid_dual_child));
        assert!(!cob.history().tips().contains(&backdated_tree_replay.id));
    }

    fn copy_to(
        repo: &git2::Repository,
        from: &PublicKey,
        to: &test::RemoteProject,
        typename: &TypeName,
        object: ObjectId,
    ) -> Result<(), git2::Error> {
        let original = {
            let name = format!("refs/namespaces/{from}/refs/cobs/{typename}/{object}");
            let r = repo.find_reference(&name)?;
            r.target().unwrap()
        };

        let name = format!(
            "refs/namespaces/{}/refs/cobs/{}/{}",
            to.identifier().to_path(),
            typename,
            object
        );
        repo.reference(&name, original, false, "copying object reference")?;
        Ok(())
    }
}

#[quickcheck]
fn parse_refstr(oid: ObjectId, typename: TypeName) {
    let suffix = refname!("refs/cobs")
        .and(Component::from(&typename))
        .and(Component::from(&oid));

    // refs/cobs/<typename>/<object_id> gives back the <typename> and <object_id>
    assert_eq!(object::parse_refstr(&suffix), Some((typename.clone(), oid)));

    // strips a single namespace
    assert_eq!(
        object::parse_refstr(&refname!("refs/namespaces/a").join(&suffix)),
        Some((typename.clone(), oid))
    );

    // strips multiple namespaces
    assert_eq!(
        object::parse_refstr(&refname!("refs/namespaces/a/refs/namespaces/b").join(&suffix)),
        Some((typename.clone(), oid))
    );

    // ignores the extra path
    assert_eq!(
        object::parse_refstr(
            &refname!("refs/namespaces/a/refs/namespaces/b")
                .join(suffix)
                .and(refname!("more/paths"))
        ),
        Some((typename, oid))
    );
}

/// Note: an invalid type name is also an invalid reference string, it
/// cannot start or end with a '.', and cannot have '..'.
#[quickcheck]
fn invalid_parse_refstr(oid: Invalid<ObjectId>, typename: TypeName) {
    let oid = RefString::try_from(oid.value).unwrap();
    let typename = Component::from(&typename);
    let suffix = refname!("refs/cobs").and(typename).and(oid);

    // All parsing will fail because `oid` is not a valid ObjectId
    assert_eq!(object::parse_refstr(&suffix), None);

    assert_eq!(
        object::parse_refstr(&refname!("refs/namespaces/a").join(&suffix)),
        None
    );

    assert_eq!(
        object::parse_refstr(&refname!("refs/namespaces/a/refs/namespaces/b").join(&suffix)),
        None
    );

    assert_eq!(
        object::parse_refstr(
            &refname!("refs/namespaces/a/refs/namespaces/b")
                .join(suffix)
                .and(refname!("more/paths"))
        ),
        None
    );
}
