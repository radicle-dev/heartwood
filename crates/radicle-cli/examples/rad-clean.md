When we have signed refs in a repository, `rad clean` keeps our namespace
and those of delegates of every accepted identity revision. We may still
need a former delegate's votes to verify the identity history.

`rad clean` also keeps an author's namespace if their COB ref establishes
reachability for an operation in our own COB histories or the repository's
identity history. Even a vote on a rejected proposal can be an ancestor
of a deciding vote on an accepted revision.

First let's look at what we have locally:

``` ~alice
$ rad ls
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [rid=:repo]   public       [base16{7}=:base]   Radicle Heartwood Protocol & Stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Let's also inspect what remotes are in the repository:

``` ~alice
$ rad inspect --sigrefs
[=alice] [oid=:alice_refs] parent
[=bob] [oid=:bob_refs] parent
```

Now let's clean the `heartwood` project:

``` ~alice
$ rad clean --repo [=repo] --no-confirm
Removed [=bob]
✓ Successfully cleaned [=repo]
```

Inspecting the remotes again, we see that Bob is now gone:

``` ~alice
$ rad inspect --sigrefs
[=alice] [=alice_refs] parent
```

Note that Bob will be fetched again if we do not untrack his
node. Currently, there is no per repository tracking so it's not
possible to stop fetching Bob for this particular repository.

Cleaning a repository again will remove no remotes, since we're
already at the minimal set of remotes:

``` ~alice
$ rad clean --repo [=repo] --no-confirm
✓ Successfully cleaned [=repo]
```

Since Eve did not fork the repository, and has no refs of their own,
when they run `rad clean` it will remove the project entirely:

``` ~eve
$ rad clean --repo [=repo] --no-confirm
Removed [=alice]
✓ Successfully cleaned [=repo]
```

And attempting to clean the repository again, or any nonexistent
repository, has no effect on the storage at all:

``` ~eve (fail)
$ rad clean --repo [=repo] --no-confirm
✗ Error: failed to resolve path '[..]/z42hL2jL4XNk6K8oHQaSWfMgCL7ji': No such file or directory; class=Os (2); code=NotFound (-3)
```
