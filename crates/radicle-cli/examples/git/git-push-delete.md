Finally, we can also delete branches with `git push`:

```
$ git ls-remote rad://z42hL2jL4XNk6K8oHQaSWfMgCL7ji/[=alice] refs/heads/*
[oid=:amended]	refs/heads/alice/1
[oid=:second]	refs/heads/alice/2
[oid=:base]	refs/heads/master
```

``` (stderr) RAD_SOCKET=/dev/null
$ git push rad :alice/1
To rad://["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo]/[=alice]
 - [deleted]         alice/1
```

```
$ git ls-remote rad://[=repo]/[=alice] refs/heads/*
[=second]	refs/heads/alice/2
[=base]	refs/heads/master
```

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout alice/2
Switched to a new branch 'alice/2'
$ git push rad HEAD:refs/patches
✓ Patch [oid=:patch] opened
To [..]
 * [new reference]   HEAD -> refs/patches
```

``` (stderr) RAD_SOCKET=/dev/null
$ git push rad alice/2 -d
To rad://[=repo]/[=alice]
 - [deleted]         alice/2
```
