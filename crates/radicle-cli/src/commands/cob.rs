mod args;

use std::collections::BTreeSet;
use std::io;
use std::path::Path;

use anyhow::{Context as _, anyhow, bail};

use chrono::prelude::*;

use nonempty::NonEmpty;

use radicle::cob;
use radicle::cob::store::CobAction;
use radicle::cob::store::access::ReadOnly;
use radicle::cob::store::access::WriteAs;
use radicle::cob::stream::CobStream as _;
use radicle::git;
use radicle::prelude::*;
use radicle::storage;
use radicle::storage::refs::SignedRefs;

use crate::git::Rev;
use crate::terminal as term;

pub use args::Args;

use args::{FilteredTypeName, Format, parse_many_embeds};

fn embeds(
    repo: &storage::git::Repository,
    files: Vec<String>,
    hashes: Vec<String>,
) -> anyhow::Result<Vec<cob::Embed<cob::Uri>>> {
    parse_many_embeds::<std::path::PathBuf>(&files)
        .chain(parse_many_embeds::<Rev>(&hashes))
        .map(|embed| embed.try_into_bytes(repo))
        .collect::<anyhow::Result<Vec<_>>>()
}

pub fn run(args: Args, ctx: impl term::Context) -> anyhow::Result<()> {
    use args::Command::*;
    use args::FilteredTypeName::*;
    use cob::cache::Update as _;
    use cob::store::Store;

    let profile = ctx.profile()?;
    let storage = &profile.storage;

    match args.command {
        Create(args::Create {
            repo,
            type_name,
            operation,
        }) => {
            let signer = profile.signer()?;
            let access = WriteAs::new(&signer);
            let repo = storage.repository_mut(repo)?;
            let embeds = embeds(&repo, operation.embed_files, operation.embed_hashes)?;

            let oid = match type_name {
                Patch => {
                    let actions = read_jsonl_actions(&operation.actions)?;
                    let mut cache = term::cob::patches_mut(&profile, &repo, &signer)?;
                    let mut store: Store<cob::patch::Patch, _, _> =
                        Store::open(&repo, access)?.identity(repo.identity_head()?);
                    let (oid, patch) = store.create(&operation.message, actions, embeds)?;
                    cache
                        .update(&repo.id(), &oid, Some(&patch), &BTreeSet::new())
                        .map_err(|err| cob::patch::Error::CacheUpdate {
                            id: oid,
                            err: err.into(),
                        })?;
                    oid
                }
                Issue => {
                    let actions = read_jsonl_actions(&operation.actions)?;
                    let mut cache = term::cob::issues_mut(&profile, &repo, &signer)?;
                    let mut store: Store<cob::issue::Issue, _, _> =
                        Store::open(&repo, access)?.identity(repo.identity_head()?);
                    let (oid, issue) = store.create(&operation.message, actions, embeds)?;
                    cache
                        .update(&repo.id(), &oid, Some(&issue), &BTreeSet::new())
                        .map_err(|err| cob::issue::Error::CacheUpdate {
                            id: oid,
                            err: err.into(),
                        })?;
                    oid
                }
                Identity => anyhow::bail!(
                    "Creation of collaborative objects of type {} is not supported.",
                    type_name
                ),
                Other(type_name) => {
                    let mut store: Store<cob::external::External, _, _> =
                        Store::open_for(&type_name, &repo, access)?;
                    let actions = read_jsonl_actions(&operation.actions)?;
                    let (oid, _) = store.create(&operation.message, actions, embeds)?;
                    oid
                }
            };
            term::println(oid);
        }
        Migrate => {
            let mut db = profile.cobs_db_mut()?;
            if db.check_version().is_ok() {
                term::success!("Collaborative objects database is already up to date");
            } else {
                let version = db.migrate(storage, term::cob::migrate::spinner())?;
                term::success!(
                    "Migrated collaborative objects database successfully (version={version})"
                );
            }
        }
        List { repo, type_name } => {
            let repo = storage.repository(repo)?;
            let cobs = radicle_cob::list::<NonEmpty<cob::Entry>, _>(
                &repo,
                FilteredTypeName::from(type_name).as_ref(),
            )?;
            for cob in cobs {
                term::println(cob.id);
            }
        }
        Log {
            repo,
            type_name,
            object,
            format,
            from,
            until,
        } => {
            let repo = storage.repository(repo)?;
            let oid = object.resolve(&repo.backend)?;

            let from = from.map(|from| from.resolve(&repo.backend)).transpose()?;
            let until = until
                .map(|until| until.resolve(&repo.backend))
                .transpose()?;

            match type_name.into() {
                Issue => operations::<cob::issue::Action>(
                    &cob::issue::TYPENAME,
                    oid,
                    from,
                    until,
                    &repo,
                    format,
                )?,
                Patch => operations::<cob::patch::Action>(
                    &cob::patch::TYPENAME,
                    oid,
                    from,
                    until,
                    &repo,
                    format,
                )?,
                Identity => operations::<cob::identity::Action>(
                    &cob::identity::TYPENAME,
                    oid,
                    from,
                    until,
                    &repo,
                    format,
                )?,
                Other(type_name) => {
                    operations::<serde_json::Value>(&type_name, oid, from, until, &repo, format)?
                }
            }
        }
        Restore {
            repo,
            type_name,
            object,
            user,
        } => {
            use radicle::node::policy::Scope;

            let repo = storage.repository_mut(repo)?;
            let policies = profile.policies()?;
            let cache = term::cob::cache_writer(&profile)?;
            let followed = policies.seed_policy(&repo.id())?.scope() == Some(Scope::Followed);
            let needs_follow = |id: &NodeId| -> anyhow::Result<bool> {
                Ok(followed && id != profile.id() && !policies.is_following(id)?)
            };
            match (type_name, object, user) {
                (Some(ty), Some(oid), None) => {
                    restore_object(&repo, &cache, &ty, &oid, followed, needs_follow)?
                }
                (None, None, Some(user)) => {
                    if needs_follow(&user)? {
                        term::hint(format!("rad follow {user}"));
                        bail!("You are not following {user}");
                    }
                    restore_user(&repo, &cache, *user)?;
                }
                _ => bail!("Specify either --type and --object together or --user"),
            }
        }
        Show {
            repo,
            objects,
            type_name,
            ..
        } => {
            let repo = storage.repository(repo)?;
            show(objects, &repo, type_name.into(), &profile)?;
        }
        Update(args::Update {
            repo,
            type_name,
            object,
            operation,
            ..
        }) => {
            let signer = &profile.signer()?;
            let repo = storage.repository_mut(repo)?;
            let oid = object.resolve::<radicle::git::Oid>(&repo.backend)?.into();
            let embeds = embeds(&repo, operation.embed_files, operation.embed_hashes)?;

            let oid = match type_name {
                Patch => {
                    let actions: Vec<cob::patch::Action> =
                        read_jsonl_actions(&operation.actions)?.into();
                    let mut patches = crate::terminal::cob::patches_mut(&profile, &repo, signer)?;
                    let mut patch = patches.get_mut(&oid)?;
                    patch.transaction(&operation.message, |tx| {
                        tx.extend(actions)?;
                        tx.embed(embeds)?;
                        Ok(())
                    })?
                }
                Issue => {
                    let actions: Vec<cob::issue::Action> =
                        read_jsonl_actions(&operation.actions)?.into();
                    let mut issues = crate::terminal::cob::issues_mut(&profile, &repo, signer)?;
                    let mut issue = issues.get_mut(&oid)?;
                    issue.transaction(&operation.message, |tx| {
                        tx.extend(actions)?;
                        tx.embed(embeds)?;
                        Ok(())
                    })?
                }
                Identity => anyhow::bail!(
                    "Update of collaborative objects of type {} is not supported.",
                    type_name
                ),
                Other(type_name) => {
                    use cob::external::{Action, External};
                    let actions: Vec<Action> = read_jsonl_actions(&operation.actions)?.into();
                    let mut store: Store<External, _, _> =
                        Store::open_for(&type_name, &repo, WriteAs::new(signer))?;
                    let tx = cob::store::Transaction::new(type_name.clone(), actions, embeds);
                    let (_, oid) = tx.commit(&operation.message, oid, &mut store)?;
                    oid
                }
            };

            term::println(oid);
        }
    }
    Ok(())
}

/// Re-evaluate the affected object once all of its refs have been restored.
fn refresh_cache(
    repo: &storage::git::Repository,
    cache: &cob::cache::StoreWriter,
    ty: &cob::TypeName,
    id: &cob::ObjectId,
) -> anyhow::Result<Option<BTreeSet<NodeId>>> {
    use cob::{issue, patch};
    if ty == &*issue::TYPENAME {
        let store = issue::Issues::open(repo, ReadOnly)?;
        let loaded = issue::Cache::open(store, cache.clone()).refresh(id)?;
        Ok(Some(loaded.unreachable_authors))
    } else if ty == &*patch::TYPENAME {
        let store = patch::Patches::open(repo, ReadOnly)?;
        let loaded = patch::Cache::open(store, cache.clone()).refresh(id)?;
        Ok(Some(loaded.unreachable_authors))
    } else {
        Ok(None)
    }
}

fn restore_object(
    repo: &storage::git::Repository,
    cache: &cob::cache::StoreWriter,
    type_name: &cob::TypeName,
    object: &cob::ObjectId,
    followed: bool,
    needs_follow: impl Fn(&NodeId) -> anyhow::Result<bool>,
) -> anyhow::Result<()> {
    let mut follow = BTreeSet::new();
    let mut failed = false;

    // A deleted ref may only be known through the user's signed history.
    let results = repo.remote_ids()?.map(|remote| -> anyhow::Result<bool> {
        let id = remote?;
        let name = git::refs::storage::cob_with_namespace(&id, type_name, object);
        restore_ref(repo, &name, || {
            let qualified = name.strip_namespace();
            for signed in signed_history(repo, id) {
                if let Some(target) = signed?.refs().get(&qualified) {
                    if needs_follow(&id)? {
                        follow.insert(id);
                        return Ok(None);
                    }
                    return Ok(Some(target));
                }
            }
            Ok(None)
        })
    });
    let mut changed = false;
    for result in results {
        match result {
            Ok(restored) => changed |= restored,
            Err(err) => {
                term::warning(format!("{err:#}"));
                failed = true;
            }
        }
    }

    // Even a partial restore can change the cached value and reveal authors
    // whose signed refs are absent locally.
    let authors = if changed {
        refresh_cache(repo, cache, type_name, object)
    } else {
        Ok(None)
    };
    let authors = authors.and_then(|authors| match authors {
        Some(authors) => Ok(authors),
        None if followed => Ok(radicle_cob::info::unreachable_authors(
            repo, type_name, object,
        )?),
        None => Ok(BTreeSet::new()),
    });
    match authors {
        Ok(authors) => {
            for author in authors {
                if needs_follow(&author)? {
                    follow.insert(author);
                }
            }
        }
        Err(err) => {
            term::warning(format!("Cannot determine missing authors: {err}"));
            failed = true;
        }
    }
    for id in &follow {
        term::hint(format!("rad follow {}", Did::from(id)));
    }
    if failed || !follow.is_empty() {
        bail!("Could not restore all namespaces for {type_name}/{object}");
    }
    let pattern = git::refs::storage::cob(type_name, object);
    let mut refs = repo.backend.references_glob(&pattern)?;
    if refs.next().transpose()?.is_none() {
        bail!("{type_name}/{object} not found in signed refs history");
    }
    Ok(())
}

fn restore_user(
    repo: &storage::git::Repository,
    cache: &cob::cache::StoreWriter,
    id: NodeId,
) -> anyhow::Result<()> {
    let mut seen = BTreeSet::new();
    let mut failed = false;

    for signed in signed_history(repo, id) {
        for (reference, target) in signed?.iter() {
            if !reference.as_str().starts_with("refs/cobs/") || seen.contains(reference) {
                continue;
            }
            let Some((ty, oid)) = radicle_cob::object::parse_refstr(reference) else {
                continue;
            };
            let name = git::refs::storage::cob_with_namespace(&id, &ty, &oid);
            // The parser also accepts extra path components.
            if name.strip_namespace().as_str() != reference.as_str() {
                continue;
            }
            // Never fall back to an older target if the newest is unavailable.
            seen.insert(reference.clone());
            let result = restore_ref(repo, &name, || Ok(Some(*target))).and_then(|changed| {
                if changed {
                    refresh_cache(repo, cache, &ty, &oid)?;
                }
                Ok(())
            });
            if let Err(err) = result {
                term::warning(format!("{err:#}"));
                failed = true;
            }
        }
    }
    if failed {
        bail!("Could not restore all COB references for {}", Did::from(id));
    }
    if seen.is_empty() {
        bail!(
            "No COB references found in signed refs history for {}",
            Did::from(id)
        );
    }
    Ok(())
}

/// Resolve the signed target only when the local reference is missing.
fn restore_ref(
    repo: &storage::git::Repository,
    name: &git::fmt::Namespaced,
    resolve: impl FnOnce() -> anyhow::Result<Option<git::Oid>>,
) -> anyhow::Result<bool> {
    use git::raw::ErrorExt as _;
    match repo.backend.find_reference(name) {
        Ok(_) => return Ok(false),
        Err(err) if err.is_not_found() => {}
        Err(err) => return Err(err.into()),
    }
    let Some(target) = resolve()? else {
        return Ok(false);
    };
    repo.backend
        .find_commit(target.into())
        .with_context(|| format!("Cannot load commit {target} for {name} from storage"))?;
    repo.backend
        .reference(name, target.into(), false, "rad cob restore")?;
    term::success!("Restored {name} at {target}");
    Ok(true)
}

/// Walk verified snapshots newest first, loading parents only on demand.
fn signed_history(
    repo: &storage::git::Repository,
    id: NodeId,
) -> impl Iterator<Item = anyhow::Result<SignedRefs>> {
    SignedRefs::history(id, repo).map(move |signed| {
        signed.with_context(|| format!("Cannot read signed refs for {}", Did::from(id)))
    })
}

fn show(
    oids: Vec<Rev>,
    repo: &storage::git::Repository,
    type_name: FilteredTypeName,
    profile: &Profile,
) -> Result<(), anyhow::Error> {
    use io::Write as _;
    let mut stdout = std::io::stdout();

    match type_name {
        FilteredTypeName::Identity => {
            use cob::identity;
            for oid in oids {
                let oid = &oid.resolve(&repo.backend)?;
                let Some(cob) = cob::get::<identity::Identity, _>(repo, type_name.as_ref(), oid)?
                else {
                    bail!(cob::store::Error::NotFound(
                        type_name.as_ref().clone(),
                        *oid
                    ));
                };
                serde_json::to_writer(&stdout, &cob.object)?;
                stdout.write_all(b"\n")?;
            }
        }
        FilteredTypeName::Issue => {
            use radicle::issue::cache::Issues as _;

            let issues = term::cob::issues(profile, repo)?;
            for oid in oids {
                let oid = &oid.resolve(&repo.backend)?;
                let Some(issue) = issues.get(oid)? else {
                    bail!(cob::store::Error::NotFound(
                        type_name.as_ref().clone(),
                        *oid
                    ))
                };
                serde_json::to_writer(&stdout, &issue)?;
                stdout.write_all(b"\n")?;
            }
        }
        FilteredTypeName::Patch => {
            use radicle::patch::cache::Patches as _;

            let patches = term::cob::patches(profile, repo)?;
            for oid in oids {
                let oid = &oid.resolve(&repo.backend)?;
                let Some(patch) = patches.get(oid)? else {
                    bail!(cob::store::Error::NotFound(
                        type_name.as_ref().clone(),
                        *oid
                    ));
                };
                serde_json::to_writer(&stdout, &patch)?;
                stdout.write_all(b"\n")?;
            }
        }
        FilteredTypeName::Other(type_name) => {
            let store = cob::store::Store::<cob::external::External, _, _>::open_for(
                &type_name, repo, ReadOnly,
            )?;
            for oid in oids {
                let oid = &oid.resolve(&repo.backend)?;
                let cob = store
                    .get(oid)?
                    .ok_or_else(|| anyhow!(cob::store::Error::NotFound(type_name.clone(), *oid)))?;
                serde_json::to_writer(&stdout, &cob)?;
                stdout.write_all(b"\n")?;
            }
        }
    }
    Ok(())
}

fn print_op_pretty<A>(op: cob::Op<A>) -> anyhow::Result<()>
where
    A: serde::Serialize,
{
    let time = DateTime::<Utc>::from(
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(op.timestamp.as_secs()),
    )
    .to_rfc2822();
    term::println(term::format::yellow(format!("commit   {}", op.id)));
    if let Some(oid) = op.identity {
        term::println(term::format::tertiary(format!("resource {oid}")));
    }
    for parent in op.parents {
        term::println(format!("parent   {parent}"));
    }
    for parent in op.related {
        term::println(format!("rel      {parent}"));
    }
    term::println(format!("author   {}", op.author));
    term::println(format!("date     {time}"));
    term::blank();
    for action in op.actions {
        let val = serde_json::to_string_pretty(&action)?;
        for line in val.lines() {
            term::indented(term::format::dim(line));
        }
        term::blank();
    }
    Ok(())
}

fn print_op_json<A>(op: cob::Op<A>) -> anyhow::Result<()>
where
    A: serde::Serialize,
{
    term::println(serde_json::to_value(&op)?);
    Ok(())
}

/// Naive implementation for reading JSONL streams,
/// see <https://jsonlines.org/>.
fn read_jsonl<R, T>(reader: io::BufReader<R>) -> anyhow::Result<Vec<T>>
where
    R: io::Read,
    T: serde::de::DeserializeOwned,
{
    use io::BufRead as _;
    let mut result: Vec<T> = Vec::new();
    for line in reader.lines() {
        result.push(serde_json::from_str(&line?)?);
    }
    Ok(result)
}

/// Tiny utility to read a [`NonEmpty`] of COB actions.
/// This is used for `rad cob create` and `rad cob update`.
fn read_jsonl_actions<A>(path: impl AsRef<Path>) -> anyhow::Result<NonEmpty<A>>
where
    A: CobAction + serde::de::DeserializeOwned,
{
    let reader = io::BufReader::new(std::fs::File::open(&path)?);

    NonEmpty::from_vec(read_jsonl(reader)?)
        .ok_or_else(|| anyhow!("at least one action is required"))
}

fn operations<A>(
    typename: &cob::TypeName,
    oid: cob::ObjectId,
    from: Option<git::Oid>,
    until: Option<git::Oid>,
    repo: &storage::git::Repository,
    format: Format,
) -> anyhow::Result<()>
where
    A: serde::Serialize,
    A: for<'de> serde::Deserialize<'de>,
{
    let history = cob::stream::CobRange::new(typename, &oid);
    let stream = cob::stream::Stream::<A>::new(&repo.backend, history, typename.clone());
    let iter = match (from, until) {
        (None, None) => stream.all()?,
        (None, Some(until)) => stream.until(until)?,
        (Some(from), None) => stream.since(from)?,
        (Some(from), Some(until)) => stream.range(from, until)?,
    };

    // Reverse
    let iter = iter.collect::<Vec<_>>().into_iter().rev();

    for op in iter {
        let op = op?;
        match format {
            Format::Json => print_op_json(op)?,
            Format::Pretty => print_op_pretty(op)?,
        }
    }

    Ok(())
}
