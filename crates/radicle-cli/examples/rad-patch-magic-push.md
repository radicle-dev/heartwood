# Magic Push Reference

First, we update the identity document to add a canonical reference rule for a new `accepted` branch, allowing delegates to merge into it.

```
$ rad id update --title "Add accepted branch" --payload xyz.radicle.crefs rules '{ "refs/heads/accepted": { "threshold": 1, "allow": "delegates" } }' -q
[..]
```

Now, let's create the `accepted` branch and push it to the repository so it becomes a tracked canonical reference:

``` (stderr)
$ git checkout -b accepted
Switched to a new branch 'accepted'
```

```
$ git commit --allow-empty -m "Initialize accepted branch"
[accepted [..]] Initialize accepted branch
```

``` (stderr)
$ git push rad accepted
✓ Canonical reference refs/heads/accepted updated to target commit [..]
To rad://[rid_key=:repo]/[=alice]
 * [new branch]      accepted -> accepted
```

We can then use the magic push reference `refs/for/<branch>` to open a patch targeting a specific branch without needing to use push options.

```
$ git checkout -b feature/1 -q
$ git commit -m "Add new feature" --allow-empty -q
```

Pushing to the magic reference:

``` (stderr)
$ git push rad HEAD:refs/for/accepted
✓ Patch [oid=:p1] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/for/accepted
```

We can see the patch is open:

```
$ rad patch show [=p1:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Initialize accepted branch                    │
│ Patch      [=p1                                   ]      │
│ Author     alice (you)                                   │
│ Head       [oid=:h1                               ]      │
│ Base       [..                                    ]      │
│ Target     accepted                                      │
│ Branches   feature/1                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add new feature                                          │
├──────────────────────────────────────────────────────────┤
│ [=h1:7] Add new feature                                  │
│ [base16{7}=:accepted] Initialize accepted branch                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [base16{7}=:base]..[=h1:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
$ rad patch list --open
╭──────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                       Author         Reviews  Head     +   -   Updated  Labels │
├──────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [..   ]  Initialize accepted branch  alice   (you)  -        [..   ]  +0  -0  now             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Now we merge the feature into the `accepted` branch:

``` (stderr)
$ git checkout accepted
Switched to branch 'accepted'
```

```
$ git merge feature/1
Updating [..]
Fast-forward
```

``` (stderr)
$ git push rad accepted
✓ Patch [=p1] merged
✓ Canonical reference refs/heads/accepted updated to target commit [..]
To rad://[=repo]/[=alice]
   [..]..[..]  accepted -> accepted
```

We can now verify that the patch has been successfully marked as merged:

```
$ rad patch show [=p1:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Initialize accepted branch                    │
│ Patch      [=p1                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=h1                                   ]      │
│ Base       [..                                    ]      │
│ Target     accepted                                      │
│ Branches   accepted, feature/1                           │
│ Commits    up to date                                    │
│ Conflicts  none                                          │
│ Status     merged                                        │
│                                                          │
│ Add new feature                                          │
├──────────────────────────────────────────────────────────┤
│ [=h1:7] Add new feature                                  │
│ [=accepted] Initialize accepted branch                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [=base]..[=h1:7] by alice (you) now │
│   └─ ✓ merged                         by alice (you)     │
╰──────────────────────────────────────────────────────────╯
$ rad patch list --merged
╭──────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                       Author         Reviews  Head     +   -   Updated  Labels │
├──────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ✓  [..   ]  Initialize accepted branch  alice   (you)  -        [..   ]  +0  -0  now             │
╰──────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Alternative, attempting to provide conflicting targets fails:

``` (fail) (stderr)
$ git push -o patch.target=master rad HEAD:refs/for/accepted
error: conflicting merge targets: push option 'refs/heads/master' and magic ref 'refs/heads/accepted' specified
error: failed to push some refs to 'rad://[=repo]/[=alice]'
```

However, if the push option and the magic ref match, it succeeds:

```
$ git checkout -b feature/2 -q
$ git commit -m "Add another feature" --allow-empty -q
```

``` (stderr)
$ git push -o patch.target=accepted rad HEAD:refs/for/accepted
✓ Patch [oid=:p2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/for/accepted
```
```
$ rad patch show [=p2:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Initialize accepted branch                    │
│ Patch      [=p2                                   ]      │
│ Author     alice (you)                                   │
│ Head       [oid=:h2                               ]      │
│ Base       [=base][base16{33}=:base_tail          ]      │
│ Target     accepted                                      │
│ Branches   feature/2                                     │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add new feature                                          │
│                                                          │
│                                                          │
│ Add another feature                                      │
├──────────────────────────────────────────────────────────┤
│ [=h2:7] Add another feature                              │
│ [=h1:7] Add new feature                                  │
│ [=accepted] Initialize accepted branch                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [=base]..[=h2:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Finally, we can also use a fully qualified branch name in the magic reference:

```
$ git checkout -b feature/3 -q
$ git commit -m "Add a third feature" --allow-empty -q
```
``` (stderr)
$ git push rad HEAD:refs/for/refs/heads/accepted
✓ Patch [oid=:p3] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/for/refs/heads/accepted
```

This will create a third feature branch and verify that pushing to `refs/for/refs/heads/accepted` successfully opens a patch.

```
$ rad patch show [=p3:7] -v
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Initialize accepted branch                                                                                                                                │
│ Patch      [=p3                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [oid=:h3                               ]                                                                                                                  │
│ Base       [=base][=base_tail                     ]                                                                                                                  │
│ Target     refs/heads/accepted                                                                                                                                       │
│ Branches   feature/3                                                                                                                                                 │
│ Commits    ahead 2, behind 0                                                                                                                                         │
│ Conflicts  none                                                                                                                                                      │
│ Status     open                                                                                                                                                      │
│                                                                                                                                                                      │
│ Add new feature                                                                                                                                                      │
│                                                                                                                                                                      │
│                                                                                                                                                                      │
│ Add another feature                                                                                                                                                  │
│                                                                                                                                                                      │
│                                                                                                                                                                      │
│ Add a third feature                                                                                                                                                  │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=h3:7] Add a third feature                                                                                                                                          │
│ [=h2:7] Add another feature                                                                                                                                          │
│ [=h1:7] Add new feature                                                                                                                                              │
│ [=accepted] Initialize accepted branch                                                                                                                                   │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=p3                                   ] with range [=base][=base_tail                     ]..[=h3                                   ] by alice (you) now │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```
