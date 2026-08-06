In this scenario, we will explore being able to rollback to a previous commit.

First we add a second delegate, Bob, to our repo. We also change the threshold
to 2:

``` ~alice
$ rad id -q --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji update --title "Add Bob" --delegate did:key:[=bob] --threshold 2
[oid=:add_bob]
```

Bob then syncs these changes and adds a new commit:

``` ~bob
$ rad sync --fetch
Fetching rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
$ git commit -m "Third commit" --allow-empty -q
$ git push rad
$ git branch -arv
  alice@[=alice]/master [base16{7}=:base] Second commit
  rad/master                                                    [base16{7}=:bob_head] Third commit
```

Alice merges these changes and pushes them, which updates the canonical head:

``` ~alice
$ rad remote add did:key:[=bob] --name bob --fetch --no-sync
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
$ git merge bob/master
Updating [=base]..[=bob_head]
Fast-forward
```

``` ~alice (stderr)
$ git push rad
✓ Canonical reference refs/heads/master updated to target commit [=bob_head][base16{33}=:bob_head_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
   [=base]..[=bob_head]  master -> master
```

Alice decides that she changes her mind about these changes and rolls back to
the previous commit:

``` ~alice
$ git reset --hard [=base]
HEAD is now at [=base] Second commit
```

Since the canonical head is still decidable from this commit she is allowed to
push and the new canonical head becomes the previous commit again:

``` ~alice (stderr)
$ git push rad -f
✓ Canonical reference refs/heads/master updated to target commit [=base][base16{33}=:base_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
 + [=bob_head]...[=base] master -> master (forced update)
```
