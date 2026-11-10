use fmt::{Component, RefString};

use radicle_git_ref_format::refname;

use crate::{ObjectId, TypeName, object, test::arbitrary::Invalid};

#[cfg(feature = "git2")]
mod git {
    use std::collections::BTreeSet;
    use std::ops::ControlFlow;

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
    use crate::change::store::Manifest;
    use crate::signatures::ExtendedSignature;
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
