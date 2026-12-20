Let's start by creating a draft patch.

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout -b feature/1 -q
$ git commit --allow-empty -q -m "First change"
$ git push -o patch.draft rad HEAD:refs/patches
✓ Patch [oid=:draft] drafted
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout master -q
$ git merge feature/1
$ git push rad master
✓ Patch [=draft] merged
✓ Canonical reference refs/heads/master updated to target commit [oid=:one]
To rad://[=repo]/[=alice]
   [base16{7}=:base]..[=one:7]  master -> master
```
