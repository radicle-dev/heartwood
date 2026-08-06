Sometimes we are a bit forgetful and miss a detail when creating a
patch. In this case we'll stack two patches by creating one after the
other.

First we add a `REQUIREMENTS` file:

```
$ git checkout -b flux-capacitor-power
$ touch REQUIREMENTS
$ git add REQUIREMENTS
$ git commit -v -m "Define power requirements"
[flux-capacitor-power [base16{7}=:reqs]] Define power requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
```
``` (stderr)
$ git push rad flux-capacitor-power
To rad://[rid_key=:repo]/[=alice]
 * [new branch]      flux-capacitor-power -> flux-capacitor-power
$ git push rad -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

And then a `README` file:
```
$ git checkout -b add-readme
$ touch README.md
$ git add README.md
$ git commit --message "Add README, just for the fun"
[add-readme [base16{7}=:docs]] Add README, just for the fun
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 README.md
```
``` (stderr)
$ git push rad -o patch.message="Add README, just for the fun" HEAD:refs/patches
✓ Patch [oid=:p2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Our second patch looks like the following:

```
$ rad patch show [=p2]
╭──────────────────────────────────────────────────────────╮
│ Title      Add README, just for the fun                  │
│ Patch      [=p2                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=docs][base16{33}=:docs_tail          ]      │
│ Base       [oid=:base                             ]      │
│ Target     master                                        │
│ Branches   add-readme                                    │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=docs] Add README, just for the fun                     │
│ [=reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [=base:7]..[=docs] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We meant to stack the patches. To exclude the requirements commit from
this patch, we create a new revision with that commit as its `base`:

```
$ rad patch --no-announce update [=p2:7] -b [=reqs] -m "Whoops, forgot to set the base"
[oid=:v2]
```

Now, if we show the patch we can see the patch's base has changed and
we have a single commit:

```
$ rad patch show [=p2:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add README, just for the fun                  │
│ Patch      [=p2                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=docs][=docs_tail                     ]      │
│ Base       [=reqs][base16{33}=:reqs_tail          ]      │
│ Target     master                                        │
│ Branches   add-readme                                    │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=docs] Add README, just for the fun                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [=base:7]..[=docs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [=reqs]..[=docs] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
