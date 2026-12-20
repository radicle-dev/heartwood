Let's say we have a local repository we've initialized:

```
$ rad ls
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [rid=:repo]   public       [base16{7}=:base]   Radicle Heartwood Protocol & Stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

We could stop seeding it if we didn't want other nodes to fetch it from us:

```
$ rad unseed [=repo]
✓ Seeding policy for [=repo] removed
```

Now, if we run `rad ls`, we see it's gone:

```
$ rad ls
Nothing to show.
$ rad ls --seeded
Nothing to show.
```

However, with the `--all` flag, we can see it still, but as local-only:

```
$ rad ls --all
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [=repo]   local        [=base]   Radicle Heartwood Protocol & Stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Hence, we also see that it isn't in our inventory and isn't seeded:

```
$ rad node inventory
$ rad seed
No seeding policies to show.
```
