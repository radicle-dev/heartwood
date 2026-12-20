```
$ cd heartwood
$ git branch -r
  alice@[=alice]/master
  rad/master
```

```
$ git ls-remote alice@[=alice] 'refs/heads/*'
[oid=:amended]	refs/heads/alice/1
[oid=:base]	refs/heads/master
```

``` (stderr)
$ git fetch alice@[=alice]
From rad://[rid_key=:repo]/[=alice]
 * [new branch]      alice/1    -> alice@[=alice]/alice/1
```

```
$ git branch -r
  alice@[=alice]/alice/1
  alice@[=alice]/master
  rad/master
```

```
$ git rev-parse alice@[=alice]/alice/1
[=amended]
```
