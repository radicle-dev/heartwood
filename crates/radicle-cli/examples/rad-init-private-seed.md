Alice allows Bob to fetch this repo, but doesn't announce it, which means
that Bob needs to know to fetch it from Alice.

``` ~alice
$ rad id -q update --title "Allow Bob" --description "" --allow did:key:[=bob]
[..]
```

First, Bob seeds the repo.

``` ~bob
$ rad seed rad:z2ug5mwNKZB8KGpBDRTrWHAMbvHCu --no-fetch
[..]
```

If Bob just tries to fetch it without specifying seeds, he gets an error:

``` ~bob (fails)
$ rad sync --repo rad:z2ug5mwNKZB8KGpBDRTrWHAMbvHCu --fetch
✗ Error: no candidate seeds were found to fetch from
```

He has to specify a seed that isn't in his routing table:

``` ~bob
$ rad sync --repo rad:z2ug5mwNKZB8KGpBDRTrWHAMbvHCu --fetch --seed [=alice]
Fetching ["rad:z2ug5mwNKZB8KGpBDRTrWHAMbvHCu"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 preferred seed(s).
🌱 Fetched from [=alice]
```

``` ~bob
$ rad ls --private --all
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [=repo]   private      [base16{7}=:base]   radicle heartwood protocol & stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Note that if multiple seeds are specified, the command succeeds as long as one
seed succeeds.

``` ~bob
$ rad sync --repo [=repo] --fetch --seed [=alice] --seed z6MkwPUeUS2fJMfc2HZN1RQTQcTTuhw4HhPySB8JeUg2mVvx
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 preferred seed(s).
🌱 Fetched from [=alice]
```
