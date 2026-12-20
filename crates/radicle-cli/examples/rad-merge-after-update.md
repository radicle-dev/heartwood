Let's start by creating a patch.

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout -b feature/1 -q
$ git commit --allow-empty -q -m "First change"
$ git push rad HEAD:refs/patches
✓ Patch [oid=:p1] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Then let's update the code and merge the updated code without updating the patch:

``` (stderr) RAD_SOCKET=/dev/null
$ git commit --amend --allow-empty -q -m "Amended change"
$ git checkout master -q
$ git merge feature/1 -q
$ git push rad master
✓ Canonical reference refs/heads/master updated to target commit [oid=:amended]
To rad://[=repo]/[=alice]
   [base16{7}=:base]..[=amended:7]  master -> master
```

As we can see, no patch is merged. Now if we go back to our patch and try to
update it, we expect it to be updated and merged:

``` (stderr) RAD_SOCKET=/dev/null
$ git checkout feature/1 -q
$ git push -f
✓ Patch [=p1:7] updated to revision [...]
✓ Patch [=p1] merged
To rad://[=repo]/[=alice]
 + [base16{7}=:one]...[=amended:7] feature/1 -> patches/[=p1] (forced update)
```
