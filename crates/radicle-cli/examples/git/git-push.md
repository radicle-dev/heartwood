```
$ git checkout -b alice/1
$ git commit -m "Alice's commit" --allow-empty -s
[alice/1 [base16{7}=:original]] Alice's commit
```

``` (stderr) RAD_SOCKET=/dev/null
$ git push rad HEAD:alice/1
To rad://[rid_key=:repo]/[=alice]
 * [new branch]      HEAD -> alice/1
```

Make sure we can't force-push without `+`:

``` (stderr)
$ git commit --amend -m "Alice's amended commit" --allow-empty -s
```
``` (stderr) (fail)
$ git push rad HEAD:alice/1
To rad://[=repo]/[=alice]
 ! [rejected]        HEAD -> alice/1 (non-fast-forward)
error: failed to push some refs to 'rad://[=repo]/[=alice]'
hint: [..]
hint: [..]
hint: [..]
hint: See the 'Note about fast-forwards' in 'git push --help' for details.
```

And that we can with `+`:

``` (stderr)
$ git push -o no-sync rad +HEAD:alice/1
To rad://[=repo]/[=alice]
 + [=original]...[base16{7}=:amended] HEAD -> alice/1 (forced update)
```

Notice that we used the `-o no-sync` push option to disable syncing after the push.

```
$ git branch -r -vv
  rad/alice/1 [=amended] Alice's amended commit
  rad/master  [base16{7}=:base] Second commit
```

List our namespaced refs:

```
$ git ls-remote rad://[=repo]/[=alice] 'refs/heads/*'
[=amended][base16{33}=:amended_tail]	refs/heads/alice/1
[=base][base16{33}=:base_tail]	refs/heads/master
```

List the canonical refs:

```
$ git ls-remote rad
[=base][=base_tail]	HEAD
[=base][=base_tail]	refs/heads/master
```

```
$ rad sync --announce
✓ Synced with 1 seed(s)
```

Note that it is forbidden to delete the default/canonical branch:

``` (fail) (stderr)
$ git push rad :master
error: refusing to delete default branch ref 'refs/heads/master'
error: failed to push some refs to 'rad://[=repo]/[=alice]'
```

If you pass an unsupported push option, you get an error:

``` (stderr) (fail)
$ git push -o alien rad HEAD:alice/2
error: unknown push option "alien"
```

We can also push a SHA-1:

```
$ git commit -m "Something good" --allow-empty -s
[alice/1 [base16{7}=:second]] Something good
$ git rev-parse HEAD
[=second][base16{33}=:second_tail]
```
``` (stderr)
$ git push -o no-sync rad [=second][=second_tail]:refs/heads/alice/2
To rad://[=repo]/[=alice]
 * [new branch]      [=second][=second_tail] -> alice/2
```
