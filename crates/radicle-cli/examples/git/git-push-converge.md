In this scenario we check that we can easily reset our canonical head to the
head of another delegate when there is divergence between the 3 delegates.

First we add our new delegates, Bob & Eve, to our repo, while also setting the
`threshold` to `3`:

``` ~alice
$ rad id update --title "Add Bob & Eve" --delegate did:key:[=bob] --delegate did:key:[=eve] --threshold 3 --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji -q
[oid=:delegates]
```

Bob and Eve will fetch the changes to ensure they hear about their delegate
responsibilities:

``` ~bob
$ rad sync --fetch
Fetching rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=eve]
🌱 Fetched from [=alice]
```

``` ~eve
$ rad sync --fetch
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=bob]
🌱 Fetched from [=alice]
```

To demonstrate the divergence, Alice, Bob, and Eve will all create a new change,
pushing to their `rad` remote -- but they won't sync to the network just yet:

``` ~alice
$ git commit -m "Alice's commit" --allow-empty -q
$ git push rad -o no-sync
$ git ls-remote rad
[oid=:base]	HEAD
[=base]	refs/heads/master
```

``` ~bob
$ git add README
$ git commit -m "Bob's commit" -q
$ git push rad -o no-sync
$ git ls-remote rad
[=base]	HEAD
[=base]	refs/heads/master
```

``` ~eve
$ git add README
$ git commit -m "Eve's commit" -q
$ git push rad -o no-sync
$ git ls-remote rad
[=base]	HEAD
[=base]	refs/heads/master
```

Alice adds Bob and Eve as remotes and starts to notice that the `no quorum was
found` error is showing up:

``` ~alice
$ rad remote add did:key:[=bob] --name bob
✓ Follow policy updated for [=bob] (bob)
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
$ rad remote add did:key:[=eve] --name eve
✓ Follow policy updated for [=eve] (eve)
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
✓ Remote eve added
✓ Remote-tracking branch eve/master created for [=eve]
```

Alice does indeed have Bob and Eve's references, however, a new canonical
`refs/heads/master` cannot be decided while they're out of quorum. This can be
remedied by the delegates agreeing upon which way to move forward. In this case,
Alice resets her `master` to `bob/master`:

``` ~alice
$ git merge bob/master
Merge made by the 'ort' strategy.
 README | 2 +-
 1 file changed, 1 insertion(+), 1 deletion(-)
$ git merge eve/master -s ours
Merge made by the 'ours' strategy.
```

She can then force push to update the canonical head to the new agreed upon
commit:

``` ~alice (stderr)
$ git push rad -f
warn: could not determine target for canonical reference 'refs/heads/master', no object with at least 3 vote(s) found (threshold not met)
warn: it is recommended to find an object (either commit or tag) to agree upon
✓ Synced with 2 seed(s)
To rad://[=repo]/[=alice]
   [base16{7}=:alice_head]..[base16{7}=:merged]  master -> master
```

``` ~bob
$ rad remote add did:key:[=alice] --name alice
✓ Follow policy updated for [=alice] (alice)
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
✓ Remote alice added
✓ Remote-tracking branch alice/master created for [=alice]
$ git reset --hard alice/master
HEAD is now at [=merged] Merge remote-tracking branch 'eve/master'
```

When we check Bob's `rad` remote, we see that the commit for `refs/heads/master`
has changed. This is actually Eve's commit as part of Alice merging above. Now
that Alice, Bob, and Eve all have this commit as part of their history it has
become the canonical `master`.

``` ~bob (stderr)
$ git push rad
✓ Canonical reference refs/heads/master updated to target commit [oid=:eve_head]
✓ Synced with 2 seed(s)
To rad://[=repo]/[=bob]
   [base16{7}=:bob_head]..[=merged]  master -> master
```

Once Eve also resets to the merge commits, the canonical `master` is set to this tip.

``` ~eve
$ rad remote add did:key:[=alice] --name alice
✓ Follow policy updated for [=alice] (alice)
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
✓ Remote alice added
✓ Remote-tracking branch alice/master created for [=alice]
$ git reset --hard alice/master
HEAD is now at [=merged] Merge remote-tracking branch 'eve/master'
```

``` ~eve (stderr)
$ git push rad
✓ Canonical reference refs/heads/master updated to target commit [=merged][base16{33}=:merged_tail]
✓ Synced with 2 seed(s)
To rad://[=repo]/[=eve]
   [=eve_head:7]..[=merged]  master -> master
```
