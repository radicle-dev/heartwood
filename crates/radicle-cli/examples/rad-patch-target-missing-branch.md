# Patches that target a branch with no canonical reference

If the target branch cannot be resolved locally or by quorum, the patch
still opens and lists. `rad patch show` reports the commit count as unknown.

## A target branch that does not exist

``` (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
```

```
$ git commit --allow-empty -m "Add new feature"
[feature/1 [base16{7}=:head]] Add new feature
```

``` (stderr)
$ git push -o patch.message="Add new feature" -o patch.target="refs/heads/nonexistent" rad HEAD:refs/patches
warn: head of the target branch `refs/heads/nonexistent` could not be resolved because there is no rule that matches it
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

The patch lists:

```
$ rad patch
╭───────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title            Author         Reviews  Head     +   -   Updated  Labels │
├───────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Add new feature  alice   (you)  -        [=head]  +0  -0  now             │
╰───────────────────────────────────────────────────────────────────────────────────────╯
```

It also shows, with the `Commits` row degraded:

```
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Add new feature                                │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [=head][base16{33}=:head_tail          ]       │
│ Base      [oid=:base                             ]       │
│ Target    nonexistent                                    │
│ Branches  feature/1                                      │
│ Commits   unknown                                        │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=head] Add new feature                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

## A target branch that exists, but is not canonical

``` (stderr)
$ git checkout master -q
$ git checkout -b sidechain
Switched to a new branch 'sidechain'
```

```
$ git commit --allow-empty -m "Start sidechain"
[sidechain [base16{7}=:side]] Start sidechain
```

``` (stderr)
$ git push rad sidechain
To rad://[=repo]/[=alice]
 * [new branch]      sidechain -> sidechain
```

``` (stderr)
$ git checkout -b feature/2
Switched to a new branch 'feature/2'
```

```
$ git commit --allow-empty -m "Add second feature"
[feature/2 [base16{7}=:head2]] Add second feature
```

``` (stderr)
$ git push -o patch.message="Add second feature" -o patch.target="refs/heads/sidechain" rad HEAD:refs/patches
warn: head of the target branch `refs/heads/sidechain` could not be resolved because there is no rule that matches it
✓ Patch [oid=:id2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Both patches list, and the second one degrades the same way:

```
$ rad patch
╭──────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title               Author         Reviews  Head     +   -   Updated  Labels │
├──────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Add new feature     alice   (you)  -        [=head]  +0  -0  now             │
│ ●  [=id2:7]  Add second feature  alice   (you)  -        [=head2]  +0  -0  now             │
╰──────────────────────────────────────────────────────────────────────────────────────────╯
```

```
$ rad patch show [=id2:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Add second feature                             │
│ Patch     [=id2                                  ]       │
│ Author    alice (you)                                    │
│ Head      [=head2][base16{33}=:head2_tail        ]       │
│ Base      [=base                                 ]       │
│ Target    sidechain                                      │
│ Branches  feature/2                                      │
│ Commits   unknown                                        │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=head2] Add second feature                               │
│ [=side] Start sidechain                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id2:7] @ [=base:7]..[=head2] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

## Retargeting with `rad cob update`

Use `rad cob update` to append an `Action::Edit` that changes the target to
`delegates`.

``` ./retarget.jsonl
{"type": "edit", "title": "Add new feature", "target": "delegates"}
```

```
$ rad cob update --repo rad:[=repo] --type xyz.radicle.patch --object [=id:7] --message "Retarget to delegates" retarget.jsonl
[..]
```

The patch now targets the default branch, and shows:

```
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Add new feature                               │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head][=head_tail                     ]      │
│ Base       [=base                                 ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=head] Add new feature                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
