Alice seeds this repository with `--scope followed`. She replied to Bob's
comment, so her copy of the issue includes it even though she no longer
has Bob's issue ref. When she shows the issue, Radicle suggests following Bob.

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
