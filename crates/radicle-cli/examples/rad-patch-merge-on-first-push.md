In some rare scenarios, a delegate will merge a patch without having first
pushed to their default branch.

Here we start off with Alice adding Bob as a delegate:

``` ~alice
$ rad id -q update --title "Add Bob" --description "Add Bob as a delegate" --delegate did:key:[=bob]
[oid=:add_bob]
```

Bob clones the repository so that he can start working on it with Alice:

``` ~bob
$ rad clone rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
✓ Seeding policy updated for rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] with scope 'followed'
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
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
$ cd heartwood
```

Alice then goes ahead and prepares a patch:

``` ~alice
$ git checkout -b flux-capacitor-power
$ touch REQUIREMENTS
$ git add REQUIREMENTS
$ git commit -v -m "Define power requirements"
[flux-capacitor-power [base16{7}=:reqs]] Define power requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
```

``` ~alice (stderr)
$ git push rad -o no-sync -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Bob, as a delegate decides to review the patch and deems it worthy to merge, so
first he syncs the repository:

``` ~bob
$ rad sync -f
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

He then checks out the patch and merges the changes in:

``` ~bob
$ rad patch checkout [=id:7]
✓ Switched to branch patch/[=id:7] at revision [=id:7]
✓ Branch patch/[=id:7] setup to track rad/patches/[=id]
$ git checkout master
Your branch is up to date with 'rad/master'.
$ git merge patch/[=id:7]
Updating [base16{7}=:base]..[=reqs]
Fast-forward
 REQUIREMENTS | 0
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
```

Bob has not pushed a `master` yet, and we can confirm this by listing the
references in storage:

``` ~bob
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   ├── xyz.radicle.id
    │   │   └── [oid=:identity]
    │   └── xyz.radicle.patch
    │       └── [=id]
    ├── heads
    │   ├── master
    │   └── patches
    │       └── [=id]
    └── rad
        ├── id
        ├── root
        └── sigrefs
```

Notice that there are no references for Bob's node ID.

Now that the changes are merged, he can push and have the patch merged:

``` ~bob (stderr)
$ git push rad master
✓ Patch [=id] merged
✓ Canonical reference refs/heads/master updated to target commit [=reqs][base16{33}=:reqs_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=bob]
 * [new branch]      master -> master
```

We can check the references again to see Bob's namespace now appear with `master`:

``` ~bob
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   ├── xyz.radicle.id
    │   │   └── [=identity]
    │   └── xyz.radicle.patch
    │       └── [=id]
    ├── heads
    │   ├── master
    │   └── patches
    │       └── [=id]
    └── rad
        ├── id
        ├── root
        └── sigrefs
[=bob]
└── refs
    ├── cobs
    │   └── xyz.radicle.patch
    │       └── [=id]
    ├── heads
    │   └── master
    └── rad
        ├── root
        └── sigrefs
```

