The `rad watch` command allows you to watch a reference and return when it
reaches a target commit.

``` ~bob
$ git rev-parse refs/remotes/alice@[=alice]/master
[oid=:base]
```

``` ~alice
$ git rev-parse master
[=base]
$ git commit --allow-empty -m "Minor update" -q
$ git rev-parse master
[oid=:target]
$ git push rad master
```

``` ~bob
$ rad watch --repo [=repo] --node [=alice] --ref 'refs/heads/master' --target [=target] --interval 500
```
