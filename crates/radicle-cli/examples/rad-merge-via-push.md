Let's start by creating two patches.

```
$ git checkout -b feature/1 -q
$ git commit --allow-empty -m "First change"
[feature/1 [base16{7}=:one]] First change
```
``` (stderr) RAD_SOCKET=/dev/null
$ git push rad HEAD:refs/patches
✓ Patch [oid=:p1] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```
```
$ git checkout -b feature/2 -q master
$ git commit --allow-empty -m "Second change"
[feature/2 [base16{7}=:two]] Second change
```
``` (stderr) RAD_SOCKET=/dev/null
$ git push rad HEAD:refs/patches
✓ Patch [oid=:p2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

This creates some remote tracking branches for us:

```
$ git branch -r
  rad/master
  rad/patches/[=p1]
  rad/patches/[=p2]
```

And some remote refs:

```
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   ├── xyz.radicle.id
    │   │   └── [oid=:identity]
    │   └── xyz.radicle.patch
    │       ├── [=p1]
    │       └── [=p2]
    ├── heads
    │   ├── master
    │   └── patches
    │       ├── [=p1]
    │       └── [=p2]
    └── rad
        ├── id
        ├── root
        └── sigrefs
```

Then let's merge the changes into `master`.

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout master
Switched to branch 'master'
$ git merge feature/1
$ git merge feature/2
```

When we push to `rad/master`, we automatically merge the patches:

``` (stderr) RAD_SOCKET=/dev/null
$ git push rad master
✓ Patch [=p1] merged
✓ Patch [=p2] merged
✓ Canonical reference refs/heads/master updated to target commit [oid=:merge]
To rad://[=repo]/[=alice]
   [base16{7}=:base]..[=merge:7]  master -> master
```
```
$ rad patch --merged
╭─────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title          Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────┤
│ ✓  [=p1:7]  First change   alice   (you)  -        [=one ]  +0  -0  now             │
│ ✓  [=p2:7]  Second change  alice   (you)  -        [=two ]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────╯
$ rad patch show [=p1]
╭──────────────────────────────────────────────────────────╮
│ Title      First change                                  │
│ Patch      [=p1                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=one][base16{33}=:one_tail            ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 0, behind 2                             │
│ Conflicts  none                                          │
│ Status     merged                                        │
├──────────────────────────────────────────────────────────┤
│ [=one ] First change                                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [..   ]..[=one ] by alice (you) now │
│   └─ ✓ merged                         by alice (you)     │
╰──────────────────────────────────────────────────────────╯
$ rad patch show [=p2]
╭──────────────────────────────────────────────────────────╮
│ Title      Second change                                 │
│ Patch      [=p2                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=two][base16{33}=:two_tail            ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/2                                     │
│ Commits    ahead 0, behind 2                             │
│ Conflicts  none                                          │
│ Status     merged                                        │
├──────────────────────────────────────────────────────────┤
│ [=two ] Second change                                    │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [..   ]..[=two ] by alice (you) now │
│   └─ ✓ merged                         by alice (you)     │
╰──────────────────────────────────────────────────────────╯
```

We can verify that the remote tracking branches were also deleted:

```
$ git branch -r
  rad/master
```

And so were the remote branches:

```
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   ├── xyz.radicle.id
    │   │   └── [=identity]
    │   └── xyz.radicle.patch
    │       ├── [=p1]
    │       └── [=p2]
    ├── heads
    │   └── master
    └── rad
        ├── id
        ├── root
        └── sigrefs
```

Finally, let's check that we can revert the second patch without affecting
the first patch, even though they were pushed together.

``` (stderr) RAD_SOCKET=/dev/null
$ git reset --hard HEAD^
$ git push -f rad
! Patch [=p2] reverted at revision [=p2:7]
✓ Canonical reference refs/heads/master updated to target commit [=one][=one_tail]
To rad://[=repo]/[=alice]
 + [=merge:7]...[=one] master -> master (forced update)
```
```
$ rad patch --all
╭─────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title          Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────┤
│ ✓  [=p1:7]  First change   alice   (you)  -        [=one ]  +0  -0  now             │
│ ●  [=p2:7]  Second change  alice   (you)  -        [=two ]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────╯
```
