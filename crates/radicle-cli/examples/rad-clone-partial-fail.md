Eve knows about three seeds.

```
$ rad node routing
╭──────────────────────────────────────────────────────────────────────────────────────╮
│ RID                                 NID                                              │
├──────────────────────────────────────────────────────────────────────────────────────┤
│ [=repo                          ]   [=alice                                        ] │
│ [=repo                          ]   [=carol                                        ] │
│ [=repo                          ]   [=bob                                          ] │
╰──────────────────────────────────────────────────────────────────────────────────────╯
```

When she tries to clone, one of those will fail to fetch. But the clone command
still returns successfully.

```
$ rad clone [=repo] --timeout 3s
✓ Seeding policy updated for [=repo] with scope 'followed'
Fetching [=repo] from the network, found 3 potential seed(s).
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
