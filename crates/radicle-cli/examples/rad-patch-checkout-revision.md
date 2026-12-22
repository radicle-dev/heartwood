We may want to checkout a particular revision of a patch.
So first, let's add another change to the patch and a `LICENSE` file.

```
$ touch LICENSE
$ git add LICENSE
$ git commit --message "Add LICENSE, just for the business"
[patch/[base16{7}=:id] [base16{7}=:code]] Add LICENSE, just for the business
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 LICENSE
$ git push rad -o patch.message="Add LICENSE, just for the business"
```

We can see the list of revisions of the patch by `show`ing it:

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id][base16{33}=:id_tail              ]      │
│ Author     alice (you)                                   │
│ Head       [=code][base16{33}=:code_tail          ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   patch/[=id  ]                                 │
│ Commits    ahead 3, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=code] Add LICENSE, just for the business               │
│ [base16{7}=:docs] Add README, just for the fun                     │
│ [base16{7}=:reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id  ] @ [..   ]..[=reqs] by alice (you) now │
│ ↑ Revision [base16{7}=:v2] @ [..   ]..[=docs] by alice (you) now │
│ ↑ Revision [base16{7}=:v3] @ [..   ]..[=code] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

So, let's checkout the previous revision:

```
$ rad patch checkout [=id] --revision [=v2] -f
✓ Switched to branch patch/[=id] at revision [=v2]
```

And we can confirm that the current commit corresponds to the README commit:

```
$ git rev-parse HEAD
[=docs][base16{33}=:docs_tail]
```
