Let's see what happens if we try to push a head which diverges from the
canonical head.

First we add a second delegate, Bob, to our repo:

``` ~alice
$ rad id update --title "Add Bob" --description "" --delegate did:key:[=bob] --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji -q
[oid=:add_bob]
```

Then, as Bob, we commit some code on top of the canonical head:

``` ~bob
$ rad sync --fetch
Fetching rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
$ rad inspect --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
$ git commit -m "Third commit" --allow-empty -q
$ git push rad
$ git branch -arv
  alice@[=alice]/master [base16{7}=:base] Second commit
  rad/master                                                    [base16{7}=:bob_head] Third commit
```

As Alice, we fetch that code, but commit on top of our own master, which is no
longer canonical, since Bob pushed a more recent commit, and the threshold is 1:

``` ~alice
$ rad remote add did:key:[=bob] --name bob --fetch --no-sync
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
$ git branch -arv
  bob/master [=bob_head] Third commit
  rad/master [=base] Second commit
$ git commit -m "Third commit by Alice" --allow-empty -q
```

If we try to push now, we get an error with a hint, telling us that we need to
integrate Bob's changes before pushing ours:

``` ~alice (stderr)
$ git push rad
warn: could not determine target commit for canonical reference 'refs/heads/master', found diverging commits [oid=:alice_head] and [=bob_head][base16{33}=:bob_head_tail], with base commit [=base][base16{33}=:base_tail] and threshold 1
warn: it is recommended to find a commit to agree upon
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
   [=base]..[=alice_head:7]  master -> master
```

We do that, and notice that we're now able to push our code:

``` ~alice
$ git pull bob master --rebase
$ git log --oneline
[base16{7}=:rebased] Third commit by Alice
[=bob_head] Third commit
[=base] Second commit
[base16{7}=:root] Initial commit
```
``` ~alice RAD_SOCKET=/dev/null (stderr)
$ git push rad -f
✓ Canonical reference refs/heads/master updated to target commit [=rebased][base16{33}=:rebased_tail]
To rad://[=repo]/[=alice]
 + [=alice_head:7]...[=rebased] master -> master (forced update)
```

One thing of note is that we can revert to an older commit as long as we are
still ahead of the other delegates.

``` ~alice
$ git reset --hard HEAD^ -q
```
``` ~alice RAD_SOCKET=/dev/null (stderr)
$ git push -f
✓ Canonical reference refs/heads/master updated to target commit [=bob_head][=bob_head_tail]
To rad://[=repo]/[=alice]
 + [=rebased]...[=bob_head] master -> master (forced update)
```
