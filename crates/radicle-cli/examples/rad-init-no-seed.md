If we initialize a public repository without seeding it, it won't be advertised:
```
$ rad init --name heartwood --description "radicle heartwood protocol & stack" --no-confirm --public --no-seed

Initializing public Radicle 👾 repository in [..]

✓ Repository heartwood created.

Your Repository ID (RID) is [rid=:repo]
You can show it any time by running `rad .` from this directory.

Your repository will be announced to the network when you start your node.
You can start your node with `rad node start`.
To push changes, run `git push`.
```
```
$ rad node inventory
```

If we then seed it, it becomes advertised in our inventory:
```
$ rad seed [=repo]
✓ Inventory updated with [=repo]
✓ Seeding policy updated for [=repo] with scope 'followed'
```
```
$ rad node inventory
[=repo]
```
