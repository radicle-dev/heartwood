When preferred seeds are configured, opening a patch outputs the patch URL.

``` (stderr)
$ git checkout -b changes -q
$ git commit --allow-empty -q -m "Changes"
$ git push rad HEAD:refs/patches
✓ Patch [oid=:id] opened
✓ Synced with 1 seed(s)

  https://radicle.network/nodes/[..]/rad:[rid_key=:repo]/patches/[=id]

To rad://[=repo]/[=bob]
 * [new reference]   HEAD -> refs/patches
```

If we update the patch, the URL is also output.

``` (stderr)
$ git commit --amend --allow-empty -q -m "Other changes"
$ git push -f
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [oid=:base] [oid=:original] [oid=:amended]

✓ Synced with 1 seed(s)

  https://radicle.network/nodes/[..]/rad:[=repo]/patches/[=id]

To rad://[=repo]/[=bob]
 + [=original:7]...[=amended:7] changes -> patches/[=id] (forced update)
```

While simply pushing a commit outputs a URL to the new source tree.

``` (stderr)
$ git checkout master -q
$ git merge changes -q
$ git push rad master
✓ Patch [=id] merged
✓ Canonical reference refs/heads/master updated to target commit [=amended]
✓ Synced with 1 seed(s)

  https://radicle.network/nodes/[..]/rad:[=repo]/tree/[=amended]

To rad://[=repo]/[=bob]
   [=base:7]..[=amended:7]  master -> master
```

Pushing an annotated tag outputs a URL to the source tree of the tagged commit,
not the tag object.

``` (stderr)
$ git tag -a v1.0 -m "Release v1.0"
$ git push rad v1.0
✓ Synced with 1 seed(s)

  https://radicle.network/nodes/[..]/rad:[=repo]/tree/[=amended]

To rad://[=repo]/[=bob]
 * [new tag]         v1.0 -> v1.0
```
