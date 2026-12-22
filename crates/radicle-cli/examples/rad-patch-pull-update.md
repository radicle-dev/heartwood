Let's look at how patch updates work.

Alice creates a repository and Bob clones it.

``` ~alice
$ rad init --name heartwood --description "radicle heartwood protocol & stack" --no-confirm --public

Initializing public Radicle 👾 repository in [..]

✓ Repository heartwood created.

Your Repository ID (RID) is rad:[rid_key=:repo]
You can show it any time by running `rad .` from this directory.

✓ Repository successfully announced to the network.

Your repository has been announced to the network and is now discoverable by peers.
You can check for any nodes that have replicated your repository by running `rad sync status`.

To push changes, run `git push`.
```

``` ~bob
$ rad clone rad:[=repo]
✓ Seeding policy updated for rad:[=repo] with scope 'followed'
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for [=alice]
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ radicle heartwood protocol & stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
```

We fork the repository by pushing to `master`, and wait for Alice to sync
our fork:

``` ~bob (stderr)
$ cd heartwood
$ git push rad master
✓ Synced with 1 seed(s)
To rad://[=repo]/[=bob]
 * [new branch]      master -> master
```

Bob then opens a patch.

``` ~bob (stderr)
$ git checkout -b bob/feature -q
$ git commit --allow-empty -m "Bob's commit #1" -q
$ git push rad -o sync -o patch.message="Bob's patch" HEAD:refs/patches
✓ Patch [oid=:id] opened
✓ Synced with 1 seed(s)
To rad://[=repo]/[=bob]
 * [new reference]   HEAD -> refs/patches
```
``` ~bob
$ git status --short --branch
## bob/feature...rad/patches/[=id]
```

Alice checks it out.

``` ~alice
$ rad patch checkout [=id]
✓ Switched to branch patch/[=id:7] at revision [=id:7]
✓ Branch patch/[=id:7] setup to track rad/patches/[=id]
$ git show
commit [oid=:h1]
Author: radicle <radicle@localhost>
Date:   Thu Dec 15 17:28:04 2022 +0000

    Bob's commit #1
```

Bob then updates the patch.

``` ~bob (stderr)
$ git commit --allow-empty -m "Bob's commit #2" -q
$ git push rad -o sync -o patch.message="Updated."
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [oid=:base] [=h1] [oid=:h2]

✓ Synced with 1 seed(s)
To rad://[=repo]/[=bob]
   [=h1:7]..[=h2:7]  bob/feature -> patches/[=id]
```

Alice pulls the update.

``` ~alice
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────────────╮
│ Title      Bob's patch                                           │
│ Patch      [=id                                   ]              │
│ Author     bob z6Mkt67…v4N1tRk                                   │
│ Head       [=h2                                   ]              │
│ Base       [..                                          ]        │
│ Target     master                                                │
│ Commits    ahead 2, behind 0                                     │
│ Conflicts  none                                                  │
│ Status     open                                                  │
├──────────────────────────────────────────────────────────────────┤
│ [=h2:7] Bob's commit #2                                          │
│ [=h1:7] Bob's commit #1                                          │
├──────────────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=h1:7] by bob z6Mkt67…v4N1tRk now │
│ ↑ Revision [=v2:7] @ [..   ]..[=h2:7] by bob z6Mkt67…v4N1tRk now │
╰──────────────────────────────────────────────────────────────────╯
$ git ls-remote rad
[=base]	HEAD
[=base]	refs/heads/master
[=h2]	refs/heads/patches/[=id]
```
``` ~alice
$ git fetch rad
$ git status --short --branch
## patch/[=id:7]...rad/patches/[=id] [behind 1]
```
``` ~alice
$ git pull
Updating [=h1:7]..[=h2:7]
Fast-forward
```
``` ~alice
$ git show
commit [=h2]
Author: radicle <radicle@localhost>
Date:   Thu Dec 15 17:28:04 2022 +0000

    Bob's commit #2
```
