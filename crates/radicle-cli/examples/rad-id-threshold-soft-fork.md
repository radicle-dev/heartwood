In some cases, a peer can create references, which includes `rad/sigrefs`,
without having pushed the canonical default branch. For example, Bob can create
an issue in the repository:

``` ~bob
$ rad issue open --title "Add Bob as a delegate" --description "We agreed to add me as a delegate, so I am creating an issue to track that work" --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
╭──────────────────────────────────────────────────────────────╮
│ Title   Add Bob as a delegate                                │
│ Issue   [oid=:issue                            ]             │
│ Author  bob (you)                                            │
│ Status  open                                                 │
│                                                              │
│ We agreed to add me as a delegate, so I am creating an issue │
│ to track that work                                           │
╰──────────────────────────────────────────────────────────────╯
✓ Synced with 1 seed(s)
```

and if we inspect Alice's references, then we will see the following:

``` ~alice
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   └── xyz.radicle.id
    │       └── [oid=:identity]
    ├── heads
    │   └── master
    └── rad
        ├── id
        ├── root
        └── sigrefs
[=bob]
└── refs
    ├── cobs
    │   └── xyz.radicle.issue
    │       └── [=issue]
    └── rad
        ├── root
        └── sigrefs
```

Despite not having the canonical branch, Alice should still be able to add Bob
as a delegate, since a threshold of 1 can still be reached:

``` ~alice
$ rad id update --title "Add Bob" --description "Add Bob as a delegate" --delegate did:key:[=bob] -q
[oid=:add_bob]
```
