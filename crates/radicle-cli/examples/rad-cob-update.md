First off, we set up a patch.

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
│ ● Revision [=id:7] @ [=base:7]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [=base:7]..[=code] by alice (you) now │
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
│ ● Revision [=id:7] @ [=base:7]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [=base:7]..[=code] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We prepare the file `revision-edit.jsonl` which contains one action (thus one line) to be applied.

```
$ sh -c 'echo "$1" > revision-edit.jsonl' sh '{"type": "revision.edit", "description": "Add README and LICENSE", "revision": "[=id]"}'
```

We now use `rad cob update` to edit the patch another time, rewriting the description.
The action itself is of type `revision.edit` and carries the parameters `revision`,
specifying the revision for which the description should be changed, and `description`,
specifying the new description.

```
$ rad cob update --repo rad:[=repo] --type xyz.radicle.patch --object [=id] --message "Edit patch" revision-edit.jsonl
[oid=:edit]
$ rad patch show --verbose [=id:7]
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Add Metadata                                                                                                                                              │
│ Patch      [=id                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [=code][=code_tail                     ]                                                                                                                  │
│ Base       [=base                                 ]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   changes                                                                                                                                                   │
│ Commits    ahead 2, behind 0                                                                                                                                         │
│ Conflicts  none                                                                                                                                                      │
│ Status     open                                                                                                                                                      │
│                                                                                                                                                                      │
│ Add README and LICENSE                                                                                                                                               │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=code] Define the LICENSE                                                                                                                                           │
│ [=docs] Add README, just for the fun                                                                                                                                 │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=id                                   ] with range [=base                                 ]..[=docs][=docs_tail                     ] by alice (you) now │
│ ↑ Revision [=v2                                   ] with range [=base                                 ]..[=code][=code_tail                     ] by alice (you) now │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Notice that the patch now has the description `Add README and LICENSE`.

We may use `rad cob update` to create a new revision altogether, as well.
Let's create yet another commit, an empty one this time, and do that.

```
$ git commit --allow-empty --message="Dummy commit for a new revision"
[changes [base16{7}=:next]] Dummy commit for a new revision
$ git rev-parse HEAD
[=next][base16{33}=:next_tail]
```

We prepare the file `revision.jsonl` which contains one action.

```
$ sh -c 'echo "$1" > revision.jsonl' sh '{"type": "revision", "description": "A new revision", "base": "[=base]", "oid": "[=next][=next_tail]"}'
```

Attempting to create the new revision right away would fail:

``` (fail)
$ rad cob update --repo rad:[=repo] --type xyz.radicle.patch --object [=id] --message "Create new revision" revision.jsonl
✗ Error: store: update error: failed to read '[=next][=next_tail]' from git odb
```

Since we are not using the remote helper `git-remote-rad` here, we need to push
the new commit to storage manually. See `fn patch_open` in `/radicle-remote-helper/src/push.rs`
for more details.

```
$ git push rad HEAD:tmp/heads/[=next][=next_tail]
$ git push rad :tmp/heads/[=next][=next_tail]
```

Now we can invoke `rad cob update`:

```
$ rad cob update --repo rad:[=repo] --type xyz.radicle.patch --object [=id] --message "Create new revision" revision.jsonl
[oid=:v3]
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add Metadata                                  │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=next][=next_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   changes                                       │
│ Commits    ahead 3, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add README and LICENSE                                   │
├──────────────────────────────────────────────────────────┤
│ [=next] Dummy commit for a new revision                  │
│ [=code] Define the LICENSE                               │
│ [=docs] Add README, just for the fun                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [=base:7]..[=code] by alice (you) now │
│ ↑ Revision [=v3:7] @ [=base:7]..[=next] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
