# Changing the target branch of a patch

Open a patch against a branch that has no canonical reference rule. The push
warns, but still opens the patch: whether a target resolves is not settled when
the patch is opened.

``` (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
```

```
$ git commit --allow-empty -m "Add new feature"
[feature/1 [base16{7}=:head]] Add new feature
```

``` (stderr)
$ git push -o patch.message="Add new feature" -o patch.message="See details." -o patch.target="refs/heads/accepted" rad HEAD:refs/patches
warn: head of the target branch `refs/heads/accepted` could not be resolved because there is no rule that matches it
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Retargeting to the same branch is a no-op (should not supply a warning):

```
$ rad patch --no-announce edit [=id:7] --target refs/heads/accepted
```

`rad patch edit --target` moves the patch to the default branch:

```
$ rad patch --no-announce edit [=id:7] --target delegates
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add new feature                               │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head][base16{33}=:head_tail          ]      │
│ Base       [oid=:base                             ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=head] Add new feature                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Retargeting to a branch that has a rule but no commits warns too, and is still
allowed:

```
$ rad id -q update --title "Add accepted branch" --payload xyz.radicle.crefs rules '{ "refs/heads/accepted": { "threshold": 1, "allow": "delegates" } }'
[..]
```

```
$ rad patch --no-announce edit [=id:7] --target refs/heads/accepted --no-message
! Warning: canonical reference `refs/heads/accepted` is missing from local storage
```

`--target` is rejected with `--revision`, which edits a revision rather than the
patch:

``` (stderr) (fail)
$ rad patch --no-announce edit [=id:7] --revision missing --target delegates
error: the argument '--revision <REVISION_ID>' cannot be used with '--target <TARGET>'

Usage: rad patch edit --revision <REVISION_ID> --no-announce <PATCH_ID>

For more information, try '--help'.
```

Editing only the title leaves the target unchanged:

```
$ rad patch --no-announce edit [=id:7] --message "Better title"
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Better title                                   │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [=head][=head_tail                     ]       │
│ Base      [=base                                 ]       │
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

