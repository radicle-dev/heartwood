``` ~alice
$ git checkout -b prepare-license
$ touch LICENSE
$ git add LICENSE
$ git commit -m "Introduce license"
[prepare-license [base16{7}=:code]] Introduce license
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 LICENSE
```

``` ~alice (stderr)
$ git push rad -o patch.draft -o patch.message="Define LICENSE for project" HEAD:refs/patches
✓ Patch [oid=:id] drafted
✓ Synced with 2 seed(s)
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

``` ~bob
$ cd heartwood
$ rad sync -f
Fetching rad:[=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=alice]
🌱 Fetched from [=seed]
$ rad patch comment [=id:7] -m "I think we should use MIT"
╭───────────────────────────╮
│ bob (you) now [base16{7}=:note]     │
│ I think we should use MIT │
╰───────────────────────────╯
✓ Synced with 2 seed(s)
```

``` ~alice
$ rad patch show [=id:7] -v
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Define LICENSE for project                                                                                                                                │
│ Patch      [=id                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [=code][base16{33}=:code_tail          ]                                                                                                                  │
│ Base       [oid=:base                             ]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   prepare-license                                                                                                                                           │
│ Commits    ahead 1, behind 0                                                                                                                                         │
│ Conflicts  none                                                                                                                                                      │
│ Status     draft                                                                                                                                                     │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=code] Introduce license                                                                                                                                            │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=id                                   ] with range [=base                                 ]..[=code][=code_tail                     ] by alice (you) now │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ bob z6Mkt67…v4N1tRk now [=note]                                                                                                                                      │
│ I think we should use MIT                                                                                                                                            │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
$ rad patch comment [=id:7] --reply-to [=note] -m "Thanks, I'll add it!"
╭─────────────────────────╮
│ alice (you) now [base16{7}=:reply] │
│ Thanks, I'll add it!    │
╰─────────────────────────╯
✓ Synced with 2 seed(s)
```

``` ~alice
$ touch MIT
$ git add MIT
$ git commit -am "Add MIT License"
[prepare-license [base16{7}=:mit]] Add MIT License
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 MIT
```

``` ~alice (stderr)
$ git push -f
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [=base] [=code][=code_tail] [=mit][base16{33}=:mit_tail]

✓ Synced with 2 seed(s)
To rad://[=repo]/[=alice]
   [=code]..[=mit]  prepare-license -> patches/[=id]
```

``` ~bob
$ rad patch review [=id:7] --accept -m "LGTM!"
✓ Patch [=id:7] accepted
✓ Synced with 2 seed(s)
$ rad patch show [=id:7] -v
╭─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Define LICENSE for project                                                                                                                                                                           │
│ Patch      [=id                                   ]                                                                                                                                                             │
│ Author     alice [=alice                                        ]                                                                                                                                               │
│ Head       [=mit][=mit_tail                       ]                                                                                                                                                             │
│ Base       [=base                                 ]                                                                                                                                                             │
│ Target     refs/heads/master                                                                                                                                                                                    │
│ Commits    ahead 2, behind 0                                                                                                                                                                                    │
│ Conflicts  none                                                                                                                                                                                                 │
│ Status     draft                                                                                                                                                                                                │
├─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=mit ] Add MIT License                                                                                                                                                                                         │
│ [=code] Introduce license                                                                                                                                                                                       │
├─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=id                                   ] with range [=base                                 ]..[=code][=code_tail                     ] by alice [=alice                                        ] now │
│ ↑ Revision [=v2                                   ] with range [=base                                 ]..[=mit][=mit_tail                       ] by alice [=alice                                        ] now │
│   └─ ✓ accepted by bob (you) now                                                                                                                                                                                │
╰─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Alice replied to Bob's comment before he posted his review.
Bob cannot delete his ref because Alice still needs it to keep
that comment reachable.

``` ~bob (fails)
$ rad patch delete [=id:7]
✗ Error: store: cannot delete [..]: removing your ref would make operations unreachable
```

``` ~alice
$ rad patch show [=id:7] -v
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Define LICENSE for project                                                                                                                                │
│ Patch      [=id                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [=mit][=mit_tail                       ]                                                                                                                  │
│ Base       [=base                                 ]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   prepare-license                                                                                                                                           │
│ Commits    ahead 2, behind 0                                                                                                                                         │
│ Conflicts  none                                                                                                                                                      │
│ Status     draft                                                                                                                                                     │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=mit ] Add MIT License                                                                                                                                              │
│ [=code] Introduce license                                                                                                                                            │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=id                                   ] with range [=base                                 ]..[=code][=code_tail                     ] by alice (you) now │
│ ↑ Revision [=v2                                   ] with range [=base                                 ]..[=mit][=mit_tail                       ] by alice (you) now │
│   └─ ✓ accepted by bob [=bob                                          ] now                                                                                          │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Alice still sees Bob's review. Since it depends on her latest revision,
she cannot delete her ref.

``` ~alice (fails)
$ rad patch delete [=id:7]
✗ Error: store: cannot delete [..]: removing your ref would make operations unreachable
```

The seed also retains Bob's review.

``` ~seed
$ rad patch show --repo rad:[=repo] [=id:7] -v
╭─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Define LICENSE for project                                                                                                                                                                           │
│ Patch      [=id                                   ]                                                                                                                                                             │
│ Author     alice [=alice                                        ]                                                                                                                                               │
│ Head       [=mit][=mit_tail                       ]                                                                                                                                                             │
│ Base       [=base                                 ]                                                                                                                                                             │
│ Target     refs/heads/master                                                                                                                                                                                    │
│ Commits    ahead 2, behind 0                                                                                                                                                                                    │
│ Conflicts  none                                                                                                                                                                                                 │
│ Status     draft                                                                                                                                                                                                │
├─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=mit ] Add MIT License                                                                                                                                                                                         │
│ [=code] Introduce license                                                                                                                                                                                       │
├─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=id                                   ] with range [=base                                 ]..[=code][=code_tail                     ] by alice [=alice                                        ] now │
│ ↑ Revision [=v2                                   ] with range [=base                                 ]..[=mit][=mit_tail                       ] by alice [=alice                                        ] now │
│   └─ ✓ accepted by bob [=bob                                          ] now                                                                                                                                     │
╰─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```
