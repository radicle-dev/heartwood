If you ever want to change the title and descriptions associated with
a patch and its revisions, we can always use the `rad patch edit`
command.

First off, we'll have to set up a patch and an updated revision:

```
$ git checkout -b changes
$ touch README.md
$ git add README.md
$ git commit --message "Add README, just for the fun"
[changes [base16{7}=:docs]] Add README, just for the fun
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 README.md
```

``` (stderr)
$ git push rad -o patch.message="Add README, just for the fun" HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

```
$ touch LICENSE
$ git add LICENSE
$ git commit -v -m "Define the LICENSE"
[changes [base16{7}=:code]] Define the LICENSE
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 LICENSE
```

``` (stderr)
$ git push -f -o patch.message="Add License"
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [oid=:base] [=docs][base16{33}=:docs_tail] [=code][base16{33}=:code_tail]

To rad://[=repo]/[=alice]
   [=docs]..[=code]  changes -> patches/[=id]
```

Let's look at the patch, to see what it looks like before editing it:

```
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add README, just for the fun                  │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=code][=code_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   changes                                       │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=code] Define the LICENSE                               │
│ [=docs] Add README, just for the fun                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=code] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We can change the title and description of the patch itself by using a
multi-line message (using two `--message` options here):

```
$ rad patch edit [=id:7] --message "Add Metadata" --message "Add README & LICENSE" --no-announce
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add Metadata                                  │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=code][=code_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   changes                                       │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add README & LICENSE                                     │
├──────────────────────────────────────────────────────────┤
│ [=code] Define the LICENSE                               │
│ [=docs] Add README, just for the fun                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=code] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Notice that the `Title` is now `Add Metadata`, and the patch now has a
description `Add README & LICENSE`.

If we want to change a specific revision's description, we can use the
`--revision` option:

```
$ rad patch edit [=id:7] --revision [=v2:7] --message "Changes: Adds LICENSE file" --no-announce
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add Metadata                                  │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=code][=code_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   changes                                       │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add README & LICENSE                                     │
├──────────────────────────────────────────────────────────┤
│ [=code] Define the LICENSE                               │
│ [=docs] Add README, just for the fun                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=code] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We can see that this didn't affect the patch's description, but
currently there's no way of seeing a revision's description in the
CLI.
