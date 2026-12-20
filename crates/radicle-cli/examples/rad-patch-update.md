Let's explore the `rad patch update` plumbing command. First we create a patch:

``` (stderr)
$ git checkout -q -b feature/1
$ git commit -q -m "Not a real change" --allow-empty
```
``` (stderr)
$ git push rad HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title     Not a real change                              │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [oid=:h1                               ]       │
│ Base      [..                                    ]       │
│ Target    master                                         │
│ Branches  feature/1                                      │
│ Commits   ahead 1, behind 0                              │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=h1:7] Not a real change                                │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=h1:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

We can make some changes to the repository:

```
$ git mv README README.md
$ git commit -q -m "Rename readme file"
```

Let's push the changes, but not to the magic ref, that way the push doesn't
update our patch:

```
$ git push rad HEAD:refs/heads/feature/1
```

Now, instead of using `git push` to update the patch, as we normally would,
we run:

```
$ rad patch update [=id] -m "Updated patch" --no-announce
[oid=:v2]
```

The command outputs the new Revision ID, which we can now see here:

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title     Not a real change                              │
│ Patch     [=id                                   ]       │
│ Author    alice (you)                                    │
│ Head      [oid=:h2                               ]       │
│ Base      [..                                    ]       │
│ Target    master                                         │
│ Branches  feature/1                                      │
│ Commits   ahead 2, behind 0                              │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=h2:7] Rename readme file                               │
│ [=h1:7] Not a real change                                │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=h1:7] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=h2:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
