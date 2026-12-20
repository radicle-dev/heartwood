It is possible to use the `rad unseed` command to specify multiple RIDs at the
same time, where each repository specified will stop being seeded.

Let's say we have multiple local repositories we've initialized:

```
$ rad ls
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [rid=:repo]   public       [base16{7}=:base]   Radicle Heartwood Protocol & Stack │
│ nixpkgs     [rid=:repo2]    public       [=base]   Home for Nix Packages              │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

We could stop seeding them if we didn't want other nodes to fetch them from us:

```
$ rad unseed [=repo] [=repo2]
✓ Seeding policy for [=repo] removed
✓ Seeding policy for [=repo2] removed
```
