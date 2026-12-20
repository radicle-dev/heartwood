To create a local bare copy of a repository on the Radicle network, we use the
`clone` command, followed by the identifier or *RID* of the repository:

```
$ rad clone rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --scope followed --bare
✓ Seeding policy updated for rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] with scope 'followed'
Fetching rad:[=repo] from the network, found [..] potential seed(s).
✓ Target met: [..] seed(s)
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for [=alice]
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ Radicle Heartwood Protocol & Stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
```

We can now have a look at the new directory that was created from the cloned
repository:

```
$ cd heartwood
$ ls
FETCH_HEAD
HEAD
config
description
hooks
info
objects
refs
```

As expected, some `git` commands fail:
``` (stderr) (fail)
$ git status
fatal: this operation must be run in a work tree
```

Let's check that the remote tracking branch was setup correctly:

```
$ git branch --remotes
  alice@[=alice]/master
  rad/master
```

The first branch is ours, and the second points to the repository delegate.
We can also take a look at the remotes:

```
$ git remote -v
alice@[=alice]	rad://[=repo]/[=alice] (fetch)
alice@[=alice]	rad://[=repo]/[=alice] (push)
rad	rad://[=repo] (fetch)
rad	rad://[=repo]/[=bob] (push)
```

Let's check the last commit!

```
$ git log -n 1
commit [oid=:base]
Author: anonymous <anonymous@radicle.example.com>
Date:   Mon Jan 1 14:39:16 2018 +0000

    Second commit
```

Cloned repositories show up in `rad ls`:
```
$ rad ls --seeded
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   rad:[=repo]   public       [=base:7]   Radicle Heartwood Protocol & Stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```
