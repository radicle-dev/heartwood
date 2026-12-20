Now that the patch is merged, we can update our master branch to the canonical
master, which includes our patch.

First, we confirm that our master is behind:
```
$ git rev-parse master
[oid=:base]
```

Then, we call `rad sync --fetch` to fetch from the maintainer:
```
$ rad sync --fetch
Fetching rad:[rid_key=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

Now let's checkout `master` and pull the maintainer's changes:
```
$ git checkout master
Your branch is up to date with 'rad/master'.
```
``` (stderr) RAD_SOCKET=/dev/null
$ git pull --all --ff
From rad://[=repo]
   [=base:7]..[base16{7}=:edit]  master     -> rad/master
From rad://[=repo]/[=alice]
   [=base:7]..[=edit]  master     -> alice@[=alice]/master
```

Now our master branch is up to date with the maintainer's master:

```
$ git rev-parse master
[=edit][base16{33}=:edit_tail]
$ git diff master..alice@[=alice]/master
```
