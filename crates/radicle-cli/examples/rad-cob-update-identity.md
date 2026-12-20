Updating the repository identity via `rad cob update` is forbidden:

```
$ rad inspect
[rid=:repo]
$ rad cob list --repo [=repo] --type xyz.radicle.id
[oid=:identity]
```

``` (fail)
$ rad cob update --repo [=repo] --type xyz.radicle.id --object [=identity] --message "Danger" /dev/null
✗ Error: Update of collaborative objects of type xyz.radicle.id is not supported.
```