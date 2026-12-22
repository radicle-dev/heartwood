Let's create a patch, merge it and then revert it.

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout -b feature/1 -q
$ git commit --allow-empty -q -m "First change"
$ git push rad HEAD:refs/patches
✓ Patch [oid=:p1] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
$ git checkout master
Switched to branch 'master'
$ git merge feature/1
$ git push rad master
✓ Patch [=p1] merged
✓ Canonical reference refs/heads/master updated to target commit [oid=:one]
To rad://[=repo]/[=alice]
   [base16{7}=:base]..[=one:7]  master -> master
```

First we see the patch as merged.

```
$ rad patch show [=p1]
╭──────────────────────────────────────────────────────────╮
│ Title      First change                                  │
│ Patch      [=p1                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=one                                  ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/1, master                             │
│ Commits    up to date                                    │
│ Conflicts  none                                          │
│ Status     merged                                        │
├──────────────────────────────────────────────────────────┤
│ [=one:7] First change                                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [..   ]..[=one:7] by alice (you) now │
│   └─ ✓ merged                         by alice (you)     │
╰──────────────────────────────────────────────────────────╯
```

Now let's revert the patch by pushing a new `master` that doesn't include
the commit.

```
$ git reset --hard HEAD^
HEAD is now at [=base] Second commit
```

When pushing, notice that we're told our patch is reverted.

``` (stderr) RAD_SOCKET=/dev/null
$ git push rad master --force
! Patch [=p1] reverted at revision [=p1:7]
✓ Canonical reference refs/heads/master updated to target commit [=base][base16{33}=:base_tail]
To rad://[=repo]/[=alice]
 + [=one:7]...[=base] master -> master (forced update)
```

The patch shows up as open again.

```
$ rad patch show [=p1]
╭──────────────────────────────────────────────────────────╮
│ Title      First change                                  │
│ Patch      [=p1                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=one                                  ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   feature/1                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=one:7] First change                                     │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [..   ]..[=one:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
