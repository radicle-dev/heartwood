# Opening a patch with an explicit base while the canonical head is unresolved

Normally, opening a patch with an explicit base should not require the
canonical head to be computed. This test sets up a two-delegate repository
with threshold 2, syncs Bob, then removes Bob's refs from Alice's storage.
The canonical head is then unresolved, but opening a patch with an explicit
base should still succeed.

``` ~alice
$ rad inspect
rad:[rid_key=:repo]
$ git rev-parse HEAD
[oid=:base]
$ rad id update --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob] --no-confirm -q
[..]
```

Remove Bob's signed refs and branch from Alice's storage:

``` ~alice
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref -d refs/namespaces/[=bob]/refs/rad/sigrefs
$ git --git-dir="$RAD_HOME/storage/[=repo]" update-ref -d refs/namespaces/[=bob]/refs/heads/master
```

Force the storage repository's `HEAD` to point at a branch that does not exist
so that `Repository::head` falls back to the canonical head.

``` ~alice
$ git --git-dir="$RAD_HOME/storage/[=repo]" symbolic-ref HEAD refs/heads/accepted
```

``` ~alice (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
```

``` ~alice
$ git commit --allow-empty -m "Add new feature"
[feature/1 [base16{7}=:head]] Add new feature
```

``` ~alice (stderr)
$ git push -o no-sync -o patch.message="Add new feature" -o patch.base="[=base]" rad HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```
