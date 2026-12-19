Bob opens an issue, pushes a branch and opens a patch. Alice is notified of
all three.

``` ~bob
$ cd heartwood
$ rad issue open --title "No license file" --description "…" -q
✓ Synced with 1 seed(s)
$ git commit -m "Change copyright" --allow-empty -q
$ git push rad HEAD:bob/copy
$ git rev-parse HEAD
[oid=:copyright]
$ git commit -m "Add notice" --allow-empty -q
$ git push rad -o patch.message="Add notice" HEAD:refs/patches
$ rad inspect
[rid=:repo]
$ rad cob list --repo [=repo] --type xyz.radicle.issue
[oid=:issue]
$ rad cob list --repo [=repo] --type xyz.radicle.patch
[oid=:patch]
```

``` ~alice
$ rad inbox --sort-by id
╭──────────────────────────────────────────────────────────────────────╮
│ heartwood                                                            │
├──────────────────────────────────────────────────────────────────────┤
│ 001   ●   [=issue:7]    No license file    issue    open      bob   now │
│ 002   ●   bob/copy   Change copyright   branch   created   bob   now │
│ 003   ●   [=patch:7]    Add notice         patch    open      bob   now │
╰──────────────────────────────────────────────────────────────────────╯
```

Bob then deletes all three, and Alice fetches the changes.

``` ~bob
$ rad issue delete [=issue:7]
✓ Synced with 1 seed(s)
$ rad patch delete [=patch:7]
✓ Synced with 1 seed(s)
$ git push rad :bob/copy
```

``` ~alice
$ rad sync --fetch
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=bob]
$ rad inbox --sort-by id
╭──────────────────────────────────────────────────────╮
│ heartwood                                            │
├──────────────────────────────────────────────────────┤
│ 002   ●   bob/copy      branch   deleted   bob   now │
╰──────────────────────────────────────────────────────╯
```

The deleted issue and patch are no longer listed, but their notifications
remain. Showing one fails with an explanation and leaves it unread, instead
of crashing.

Nothing is written to the error stream, where a crash would print its
panic message.

``` ~alice (stderr) (fail)
$ rad inbox show 1
```

``` ~alice (fail)
$ rad inbox show 1
✗ Error: issue `[=issue]` of notification 1 was not found
✗ Hint: the issue may have been deleted; to remove the notification, run `rad inbox clear 1`
```

``` ~alice (fail)
$ rad inbox show 3
✗ Error: patch `[=patch]` of notification 3 was not found
✗ Hint: the patch may have been deleted; to remove the notification, run `rad inbox clear 3`
```

The deleted branch is listed. Showing it says that it was deleted, and marks
it as read.

``` ~alice
$ rad inbox show 2
Branch `bob/copy` was deleted; it pointed to [=copyright]
$ rad inbox --sort-by id
╭─────────────────────────────────────────────────────╮
│ heartwood                                           │
├─────────────────────────────────────────────────────┤
│ 002      bob/copy      branch   deleted   bob   now │
╰─────────────────────────────────────────────────────╯
```

The notifications can be cleared.

``` ~alice
$ rad inbox clear 1 2 3
✓ Cleared 3 item(s) from your inbox
```
