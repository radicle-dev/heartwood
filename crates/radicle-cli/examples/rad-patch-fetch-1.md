This is a simple test to ensure the behavior of our remote helper is correct.

``` ~alice
$ git rev-parse master
[oid=:base]
$ git checkout -b alice/1 -q
$ git commit --allow-empty -m "Change #1" -q
$ git rev-parse HEAD
[oid=:change]
$ git push rad HEAD:alice/1
```

``` ~bob
$ git status
On branch master
Your branch is up to date with 'rad/master'.

nothing to commit, working tree clean
$ git fetch --all
Fetching rad
Fetching alice@[=alice]
$ cat .git/FETCH_HEAD
[=base]		branch 'master' of rad://[rid_key=:repo]
[=change]	not-for-merge	branch 'alice/1' of rad://[=repo]/[=alice]
[=base]	not-for-merge	branch 'master' of rad://[=repo]/[=alice]
$ git merge FETCH_HEAD
Already up to date.
$ git rev-parse master
[=base]
$ git rev-parse HEAD
[=base]
```
