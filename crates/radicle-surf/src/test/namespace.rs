use radicle_git_ref_format::{component, pattern, refname};

use crate::{Branch, Error, Glob, Repository};

use super::platinum;

#[test]
fn switch_to_banana() -> Result<(), Error> {
    let mut repo = Repository::open(platinum::get())?;
    let master_head = repo.history(Branch::local(refname!("master")))?.head().id;
    repo.switch_namespace(&refname!("golden"))?;
    let history_banana = repo.history(Branch::local(refname!("banana")))?;

    assert_ne!(master_head, history_banana.head().id);

    Ok(())
}

#[test]
fn scoped_namespace() -> Result<(), Error> {
    let mut repo = Repository::open(platinum::get())?;
    repo.switch_namespace(&refname!("me"))?;
    let namespace = repo.with_namespace(&refname!("golden"), |repo| repo.which_namespace())?;
    assert_eq!(namespace, Some("golden".parse()?));
    assert_eq!(repo.which_namespace()?, Some("me".parse()?));
    Ok(())
}

#[test]
fn me_namespace() -> Result<(), Error> {
    let mut repo = Repository::open(platinum::get())?;
    let master_head = repo.history(Branch::local(refname!("master")))?.head().id;

    assert_eq!(repo.which_namespace().unwrap(), None);

    repo.switch_namespace(&refname!("me"))?;
    assert_eq!(repo.which_namespace().unwrap(), Some("me".parse()?));

    let history_feature = repo.history(Branch::local(refname!("feature/#1194")))?;
    assert_eq!(master_head, history_feature.head().id);

    let expected_branches: Vec<Branch> = vec![Branch::local(refname!("feature/#1194"))];
    let mut branches = repo
        .branches(Glob::all_heads())?
        .collect::<Result<Vec<_>, _>>()?;
    branches.sort();

    assert_eq!(expected_branches, branches);

    let expected_branches: Vec<Branch> = vec![Branch::remote(
        component!("fein"),
        refname!("heads/feature/#1194"),
    )];
    let mut branches = repo
        .branches(Glob::remotes(pattern!("fein/*")))?
        .collect::<Result<Vec<_>, _>>()?;
    branches.sort();

    assert_eq!(expected_branches, branches);

    Ok(())
}

#[test]
fn golden_namespace() -> Result<(), Error> {
    let mut repo = Repository::open(platinum::get())?;
    let master_head = repo.history(Branch::local(refname!("master")))?.head().id;

    assert_eq!(repo.which_namespace().unwrap(), None);

    repo.switch_namespace(&refname!("golden"))?;

    assert_eq!(repo.which_namespace().unwrap(), Some("golden".parse()?));

    let golden_history = repo.history(Branch::local(refname!("master")))?;
    assert_eq!(master_head, golden_history.head().id);

    let expected_branches: Vec<Branch> = vec![
        Branch::local(refname!("banana")),
        Branch::local(refname!("master")),
    ];
    let mut branches = repo
        .branches(Glob::all_heads())?
        .collect::<Result<Vec<_>, _>>()?;
    branches.sort();

    assert_eq!(expected_branches, branches);

    // NOTE: these tests used to remove the categories, i.e. heads & tags, but that
    // was specialised logic based on the radicle-link storage layout.
    let remote = component!("kickflip");
    let expected_branches: Vec<Branch> = vec![
        Branch::remote(remote.clone(), refname!("heads/fakie/bigspin")),
        Branch::remote(remote.clone(), refname!("heads/heelflip")),
        Branch::remote(remote, refname!("tags/v0.1.0")),
    ];
    let mut branches = repo
        .branches(Glob::remotes(pattern!("kickflip/*")))?
        .collect::<Result<Vec<_>, _>>()?;
    branches.sort();

    assert_eq!(expected_branches, branches);

    Ok(())
}

#[test]
fn silver_namespace() -> Result<(), Error> {
    let mut repo = Repository::open(platinum::get())?;
    let master_head = repo.history(Branch::local(refname!("master")))?.head().id;

    assert_eq!(repo.which_namespace().unwrap(), None);

    repo.switch_namespace(&refname!("golden/silver"))?;
    assert_eq!(
        repo.which_namespace().unwrap(),
        Some("golden/silver".parse()?)
    );
    let silver_history = repo.history(Branch::local(refname!("master")))?;
    assert_ne!(master_head, silver_history.head().id);

    let expected_branches: Vec<Branch> = vec![Branch::local(refname!("master"))];
    let mut branches = repo
        .branches(Glob::all_heads().branches().and(Glob::all_remotes()))?
        .collect::<Result<Vec<_>, _>>()?;
    branches.sort();

    assert_eq!(expected_branches, branches);

    Ok(())
}
