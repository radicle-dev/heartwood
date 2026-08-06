# Patches targeting a canonical reference with no commits

Add a canonical reference rule for `accepted`. Initially no delegate has
pushed the branch, so there is no quorum for `refs/heads/accepted`.

```
$ rad id -q update --title "Add accepted branch" --payload xyz.radicle.crefs rules '{ "refs/heads/accepted": { "threshold": 1, "allow": "delegates" } }'
[..]
```

The rule exists, so `refs/heads/accepted` is a valid target. Open a patch for it:

``` (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
```

```
$ git commit --allow-empty -m "Add new feature"
[feature/1 [base16{7}=:head]] Add new feature
```

``` (stderr)
$ git push -o patch.message="Add new feature" -o patch.target="refs/heads/accepted" rad HEAD:refs/patches
warn: canonical reference `refs/heads/accepted` is missing from local storage
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

```
$ rad patch
╭───────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title            Author         Reviews  Head     +   -   Updated  Labels │
├───────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Add new feature  alice   (you)  -        [=head]  +0  -0  now             │
╰───────────────────────────────────────────────────────────────────────────────────────╯
```

Showing it works, with the `Commits` row degraded:

```
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Add new feature                                │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [=head][base16{33}=:head_tail          ]       │
│ Base      [oid=:base                             ]       │
│ Target    accepted                                       │
│ Branches  feature/1                                      │
│ Commits   unknown                                        │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=head] Add new feature                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Now point Alice's namespaced `accepted` branch at the feature commit,
leaving the top-level reference absent. Alice's vote establishes quorum,
so the patch is up to date with `accepted` even though it is one commit
ahead of `master`.

```
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref refs/namespaces/[=alice]/refs/heads/accepted [=head][=head_tail]
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add new feature                               │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head][=head_tail                     ]      │
│ Base       [=base                                 ]      │
│ Target     accepted                                      │
│ Branches   feature/1                                     │
│ Commits    up to date                                    │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=head] Add new feature                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
