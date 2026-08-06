# Showing a default-target patch when canonical head is unresolved

Alice and Bob are delegates with threshold `2`. Bob's fork was synced
earlier, but now Bob's refs are unavailable to Alice and the canonical
default branch cannot be computed.

First, create a patch against the default branch:

``` ~alice (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
$ git commit -a -m "Add things" -q --allow-empty
```

``` ~alice (stderr)
$ git push -o no-sync -o patch.message="Add things #1" -o patch.message="See commits for details." rad HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Then add Bob as a delegate with threshold `2` (Bob already has a fork,
so the identity update succeeds):

``` ~alice
$ rad id -q --no-confirm update --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob]
[..]
```

Now simulate the canonical default branch becoming unresolved: Bob's
refs are gone and the canonical `master` ref is missing:

``` ~alice
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref -d refs/namespaces/[=bob]/refs/rad/sigrefs
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref -d refs/namespaces/[=bob]/refs/heads/master
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref -d refs/heads/master
```

`rad patch show` degrades the commits row instead of failing, because
resolving the default target would require the canonical head, which
cannot be computed:

``` ~alice
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title     Add things #1                                  │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [oid=:head                             ]       │
│ Base      [oid=:base                             ]       │
│ Target    master                                         │
│ Branches  feature/1                                      │
│ Commits   unknown                                        │
│ Status    open                                           │
│                                                          │
│ See commits for details.                                 │
├──────────────────────────────────────────────────────────┤
│ [=head:7] Add things                                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [=base:7]..[=head:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
