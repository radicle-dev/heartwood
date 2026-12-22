Let's say we have some changes in a branch:

```
$ git checkout -b cloudhead/draft
$ git commit -a -m "Nothing to see here.." -q --allow-empty
```

To open a patch in draft mode, we use the `--draft` option:

``` (stderr)
$ git push -o patch.draft -o patch.message="Nothing yet" rad HEAD:refs/patches
✓ Patch [oid=:id] drafted
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

We can confirm it's a draft by running `show`:

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Nothing yet                                   │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [oid=:head                             ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   cloudhead/draft                               │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     draft                                         │
├──────────────────────────────────────────────────────────┤
│ [=head:7] Nothing to see here..                            │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=head:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Once the patch is ready for review, we can use the `ready` command:

```
$ rad patch ready [=id] --no-announce
```

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Nothing yet                                   │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head                                 ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   cloudhead/draft                               │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
├──────────────────────────────────────────────────────────┤
│ [=head:7] Nothing to see here..                            │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=head:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

If for whatever reason, it needed to go back into draft mode, we could use
the `--undo` flag:

```
$ rad patch ready --undo [=id] --no-announce
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Nothing yet                                   │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head                                 ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   cloudhead/draft                               │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     draft                                         │
├──────────────────────────────────────────────────────────┤
│ [=head:7] Nothing to see here..                            │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=head:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
