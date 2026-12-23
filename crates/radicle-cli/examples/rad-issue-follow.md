Alice seeds this repository with `--scope followed`. After she loses Bob's
issue ref, the cache omits his tree-signed comment and her reply to it.
Showing the issue suggests following Bob.

``` ~alice
$ rad issue show [=issue] --repo [=repo] --header
╭──────────────────────────────────────────────────╮
│ Title   Build fails                              │
│ Issue   [=issue                                ] │
│ Author  alice (you)                              │
│ Status  open                                     │
│                                                  │
│ The build fails on Linux.                        │
╰──────────────────────────────────────────────────╯
! Warning: Some operations are unreachable from their authors' namespaces.
✗ Hint: rad follow did:key:[=bob]
```

Once Alice follows Bob, the hint disappears even before she fetches his refs.

``` ~alice
$ rad follow did:key:[=bob]
✓ Follow policy updated for [=bob]
$ rad issue show [=issue] --repo [=repo] --header
╭──────────────────────────────────────────────────╮
│ Title   Build fails                              │
│ Issue   [=issue                                ] │
│ Author  alice (you)                              │
│ Status  open                                     │
│                                                  │
│ The build fails on Linux.                        │
╰──────────────────────────────────────────────────╯
```

Until Alice fetches Bob's ref, updating the issue would discard her reply.

``` ~alice (fail)
$ rad issue state [=issue] --solved --repo [=repo] --no-announce
✗ Error: store: update error: cannot update [=issue]: your tip [=tip] was pruned. Try fetching these namespaces: [=bob]
```
