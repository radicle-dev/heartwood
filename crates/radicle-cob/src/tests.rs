use fmt::{Component, RefString};

use radicle_git_ref_format::refname;

use crate::{ObjectId, TypeName, object, test::arbitrary::Invalid};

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
            .unwrap()
            .head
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
        let cob = graph
            .unwrap()
            .evaluate::<_, NonEmpty<Entry>>(&f.storage)
            .unwrap();
        assert_eq!(cob.object.len(), 3);
        assert_eq!(
            authors,
            BTreeSet::from([*f.signer.public_key(), *bob.public_key()])
        );
        assert_eq!(
            crate::info::unreachable_authors(&f.storage, &f.typename, &object).unwrap(),
            authors
        );

        let loaded =
            crate::get_with_reachability::<NonEmpty<Entry>, _>(&f.storage, &f.typename, &object)
                .unwrap()
                .unwrap();
        assert_eq!(loaded.unreachable_authors, authors);
        assert_eq!(loaded.object.object.len(), 3);

        let other = f.store_tree_only_as(&f.signer, vec![], b"other", 400);
        f.publish(other.id.into(), other.id);
        let listed = crate::list_with_reachability::<NonEmpty<Entry>, _>(&f.storage, &f.typename)
            .unwrap()
            .into_iter()
            .map(|loaded| (loaded.object.id, loaded.unreachable_authors))
            .collect::<std::collections::BTreeMap<_, _>>();
        assert_eq!(
            listed,
            std::collections::BTreeMap::from([
                (object, authors),
                (ObjectId::from(other.id), BTreeSet::new()),
            ])
        );

        f.publish(object, root.id);
        let (graph, authors) = load();
        assert_eq!(graph.unwrap().number_of_nodes(), 3);
        assert_eq!(authors, BTreeSet::from([*bob.public_key()]));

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
        assert_eq!(graph.unwrap().number_of_nodes(), 1);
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
