```
$ rad clone rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --scope all
✓ Seeding policy updated for rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] with scope 'all'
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
```

We can now have a look at the new working copy that was created from the cloned
repository:

```
$ cd heartwood
$ cat README
Hello World!
```

Let's check that we have Bob and Alice's namespaces in storage:

```
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   └── xyz.radicle.id
    │       └── [...]
    ├── heads
    │   └── master
    └── rad
        ├── id
        ├── root
        └── sigrefs
[=bob]
└── refs
    ├── heads
    │   └── master
    └── rad
        ├── root
        └── sigrefs
```

We can then set up a git remote for `bob`:

```
$ rad remote add [=bob] --name bob --no-sync --fetch
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
$ git branch --remotes
  alice@[=alice]/master
  bob/master
  rad/master
```

We can also create our own fork just by pushing:

``` (stderr)
$ git push -o no-sync rad master
To rad://[=repo]/[=eve]
 * [new branch]      master -> master
```
```
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   └── xyz.radicle.id
    │       └── [...]
    ├── heads
    │   └── master
    └── rad
        ├── id
        ├── root
        └── sigrefs
[=bob]
└── refs
    ├── heads
    │   └── master
    └── rad
        ├── root
        └── sigrefs
[=eve]
└── refs
    ├── heads
    │   └── master
    └── rad
        ├── root
        └── sigrefs
```
