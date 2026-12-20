Testing pulling, fetching and the `FETCH_HEAD`.

``` ~bob
$ git push rad
$ git checkout -b bob/1 -q
$ git commit --allow-empty -m "Changes #1" -q
$ git push -o patch.message="Changes" rad HEAD:refs/patches
$ git config branch.bob/1.merge
refs/heads/patches/[oid=:id]
```

``` ~alice
$ git checkout -b alice/1 -q
$ git rev-parse HEAD
[oid=:base]
$ git checkout master -q
$ rad patch checkout [=id:7]
✓ Switched to branch patch/[=id:7] at revision [=id:7]
✓ Branch patch/[=id:7] setup to track rad/patches/[=id]
$ rad remote add [=bob]
✓ Follow policy updated for [=bob]
Fetching rad:[rid_key=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
✓ Remote bob@[=bob] added
✓ Remote-tracking branch bob@[=bob]/master created for [=bob]
$ git checkout master -q
$ cat .git/FETCH_HEAD
[=base]	not-for-merge	branch 'master' of rad://[=repo]/[=bob]
[oid=:h1]	not-for-merge	branch 'patches/[=id]' of rad://[=repo]/[=bob]
$ git rev-parse master
[=base]
```

``` ~alice (stderr)
$ git checkout patch/[=id:7] -q
$ git commit --allow-empty -m "Changes #2" -q
$ git push
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [=base] [=h1] [oid=:h2]

✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
 * [new branch]      patch/[=id:7] -> patches/[=id]
```

``` ~bob
$ git commit --allow-empty -m "Changes #2" -q
$ git push
```

``` ~alice (stderr)
$ git checkout master -q
$ git pull
From rad://[=repo]
 + [=h2:7]...[=h1:7] patches/[=id] -> rad/patches/[=id]  (forced update)
$ git checkout - -q
$ git commit --allow-empty -m "Changes #3" -q
$ git push
✓ Patch [=id:7] updated to revision [oid=:v3]
To compare against your previous revision [=id:7], run:

   git range-diff [=base] [=h1] [oid=:h3]

✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
   [=h2:7]..[=h3:7]  patch/[=id:7] -> patches/[=id]
```

``` ~alice
$ cat .git/FETCH_HEAD
[=base]		branch 'master' of rad://[=repo]
[=h1]	not-for-merge	branch 'patches/[=id]' of rad://[=repo]
```

``` ~bob (stderr)
$ git checkout master -q
$ git pull
From rad://[=repo]
 + [=h2:7]...[=h1:7] patches/[=id] -> rad/patches/[=id]  (forced update)
```

``` ~bob
$ git rev-parse master
[=base]
```
