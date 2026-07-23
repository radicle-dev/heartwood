Bob has fetched the project but has not forked it yet. Only Alice has
a namespace in the repository:

```
$ rad inspect --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --refs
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
```

To remedy this, we can use the `rad fork` command for the project we
wish to fork:

```
$ rad fork rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
✓ Forked repository ["rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] for [=bob]
```

Now, if we `rad inspect` the project's refs again we will see that we
have a copy of the main set of refs:

```
$ rad inspect --repo [=repo] --refs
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

We are now able to set up a remote in our own working copy of the
project and push to our own fork.
