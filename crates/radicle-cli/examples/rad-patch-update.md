Let's explore the `rad patch update` plumbing command. First we create a patch:

``` (stderr)
$ git checkout -q -b feature/1
$ git commit -q -m "Not a real change" --allow-empty
```
``` (stderr)
$ git push rad HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Not a real change                             │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [oid=:h1                               ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=h1:7] Not a real change                                │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=h1:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We can make some changes to the repository:

```
$ git mv README README.md
$ git commit -q -m "Rename readme file"
```

Let's push the changes, but not to the magic ref, that way the push doesn't
update our patch:

```
$ git push rad HEAD:refs/heads/feature/1
```

Now, instead of using `git push` to update the patch, as we normally would,
we run:

```
$ rad patch --no-announce update [=id] -m "Updated patch"
[oid=:v2]
```

The command outputs the new Revision ID, which we can now see here:

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Not a real change                             │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [oid=:h2                               ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=h2:7] Rename readme file                               │
│ [=h1:7] Not a real change                                │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=h1:7] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=h2:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Retarget the patch to a branch that already includes the first commit.
Updating the same head now creates a revision with a different base.
Repeating the update with that base explicitly should do nothing.

```
$ rad id -q update --title "Add accepted branch" --payload xyz.radicle.crefs rules '{ "refs/heads/accepted": { "threshold": 1, "allow": "delegates" } }'
[oid=:rules]
$ git push rad [=h1]:refs/heads/accepted
$ rad patch --no-announce edit [=id] --target refs/heads/accepted
$ rad patch --no-announce update [=id] -m "Update base"
[oid=:v3]
$ rad patch --no-announce update [=id] --base [=h1] --no-message
```

A push to the patch branch uses the same target. Again, specifying the
expected base explicitly leaves the revision unchanged.

```
$ git commit -q --allow-empty -m "Another change"
$ git push rad HEAD:refs/heads/patches/[=id]
$ rad patch --no-announce update [=id] --base [=h1] --no-message
```

When the target cannot be resolved, an update needs an explicit base.

```
$ rad patch --no-announce edit [=id] --target refs/heads/missing
! Warning: head of the target branch `refs/heads/missing` could not be resolved because there is no rule that matches it
```

``` (fail)
$ rad patch --no-announce update [=id] --no-message
✗ Error: head of the target branch `refs/heads/missing` could not be resolved because there is no rule that matches it
```

```
$ rad patch --no-announce update [=id] --base [=h2] --no-message
[oid=:v5]
```
