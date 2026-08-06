``` ~alice
$ rad id -q --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji update --title "Add Bob" --delegate did:key:[=bob]
[oid=:add_bob]
```

``` ~bob
$ rad sync --fetch
Fetching rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

``` ~alice
$ git commit -m "New changes" --allow-empty -q
$ git push rad master -o no-sync
```

``` ~alice
$ git commit --amend -m "Neue Änderungen" --allow-empty -q
```

``` ~alice (stderr)
$ git push rad master -f
✓ Canonical reference refs/heads/master updated to target commit [oid=:amended]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
 + [base16{7}=:original]...[=amended:7] master -> master (forced update)
```
