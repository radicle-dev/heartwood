When you try to clone or sync without your node running, it gives you an error:

``` ~bob (fail)
$ rad clone [=repo]
✗ Error: to clone a repository, your node must be running. To start it, run `rad node start`
```

``` ~eve (fail)
$ rad sync --fetch --repo [=repo] --seed z6MksmpU5b1dS7oaqF2bHXhQi1DWy2hB7Mh9CuN7y1DN6QSz
✗ Error: to sync a repository, your node must be running. To start it, run `rad node start`
```

Note that seeding works fine without a running node:

``` ~alice
$ rad seed [=repo]
✓ Seeding policy updated for [=repo] with scope 'followed'
```
