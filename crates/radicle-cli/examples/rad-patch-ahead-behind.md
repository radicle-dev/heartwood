In this example, we explore how the `ahead/behind` indicator works, and what is
shown as diffs in the case of divergent branches.

First we add the `CONTRIBUTORS` file to `master`, which contains one entry:
```
$ git checkout -q master
$ git add CONTRIBUTORS
$ git commit -a -q -m "Add contributors"
$ git push rad master
$ cat CONTRIBUTORS
Alice Jones
```

Then we create a feature branch which adds another entry:
```
$ git checkout -q -b feature/1
$ sed -i '$a Alan K' CONTRIBUTORS
$ git commit -a -q -m "Add Alan"
```

We go back to master, and add a different second entry, essentially forking
the history:
```
$ git checkout -q master
$ sed -i '$a Jason Bourne' CONTRIBUTORS
$ git commit -a -q -m "Add Jason"
$ git push rad master
$ git log --graph --decorate --abbrev-commit --pretty=oneline --all
* [base16{7}=:alan] (feature/1) Add Alan
| * [base16{7}=:jason] (HEAD -> master, rad/master) Add Jason
|/ [..]
* [base16{7}=:contributors] Add contributors
* [base16{7}=:base] Second commit
* [base16{7}=:root] Initial commit
```

Then we create a patch from `feature/1`:
``` (stderr)
$ git push rad feature/1:refs/patches
✓ Patch [oid=:p1] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   feature/1 -> refs/patches
```

When listing, we see that it has one addition:
```
$ rad patch list
╭────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title     Author         Reviews  Head     +   -   Updated  Labels │
├────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=p1:7]  Add Alan  alice   (you)  -        [=alan]  +1  -0  now             │
╰────────────────────────────────────────────────────────────────────────────────╯
```

When showing the patch, we see that it is `ahead 1, behind 1`, since master has
diverged by one commit:
```
$ rad patch show -v -p [=p1:7]
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Add Alan                                                                                                                                                  │
│ Patch      [=p1                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [=alan][base16{33}=:alan_tail          ]                                                                                                                  │
│ Base       [=contributors][base16{33}=:contributors_tail]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   feature/1                                                                                                                                                 │
│ Commits    ahead 1, behind 1                                                                                                                                         │
│ Conflicts  1 file, 1 text hunk, 2 lines                                                                                                                              │
│ Status     open                                                                                                                                                      │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=alan] Add Alan                                                                                                                                                     │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=p1                                   ] with range [=contributors][=contributors_tail     ]..[=alan][=alan_tail                     ] by alice (you) now │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

commit [=alan][=alan_tail]
Author: radicle <radicle@localhost>
Date:   Thu Dec 15 17:28:04 2022 +0000

    Add Alan

diff --git a/CONTRIBUTORS b/CONTRIBUTORS
index [base16{7}=:old_blob]..[base16{7}=:new_blob] 100644
--- a/CONTRIBUTORS
+++ b/CONTRIBUTORS
@@ -1 +1,2 @@
 Alice Jones
+Alan K

```

Then, we stack another change onto `feature/1`, adding another contributor:
``` (stderr)
$ git checkout -q -b feature/2 feature/1
$ sed -i '$a Mel Farna' CONTRIBUTORS
$ git commit -a -q -m "Add Mel"
$ git push -o patch.message="Add Mel" rad HEAD:refs/patches
✓ Patch [oid=:p2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

When we look at the patch, we see that it has both commits, because this new
patch uses the same base as the previous patch:
```
$ rad patch show -v [=p2]
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Add Mel                                                                                                                                                   │
│ Patch      [=p2                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [oid=:mel                              ]                                                                                                                  │
│ Base       [=contributors][=contributors_tail     ]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   feature/2                                                                                                                                                 │
│ Commits    ahead 2, behind 1                                                                                                                                         │
│ Conflicts  1 file, 1 text hunk, 3 lines                                                                                                                              │
│ Status     open                                                                                                                                                      │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=mel:7] Add Mel                                                                                                                                                      │
│ [=alan] Add Alan                                                                                                                                                     │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=p2                                   ] with range [=contributors][=contributors_tail     ]..[=mel                                  ] by alice (you) now │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

If we want to instead create a "stacked" patch, we can do so with the
`patch.base` push option:

``` (stderr)
$ git push -o patch.message="Add Mel #2" -o patch.base=HEAD^ rad HEAD:refs/patches
✓ Patch [oid=:p3] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

As you'll notice, using the previous patch as the base, we only see the
`Add Mel` commit listed for this new patch.

However, since the patch is still intended to be merged into `master`, we see
that it is still two commits ahead and one behind from `master`.

```
$ rad patch show -v [=p3]
╭──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Title      Add Mel #2                                                                                                                                                │
│ Patch      [=p3                                   ]                                                                                                                  │
│ Author     alice (you)                                                                                                                                               │
│ Head       [=mel                                  ]                                                                                                                  │
│ Base       [=alan][=alan_tail                     ]                                                                                                                  │
│ Target     refs/heads/master                                                                                                                                         │
│ Branches   feature/2                                                                                                                                                 │
│ Commits    ahead 2, behind 1                                                                                                                                         │
│ Conflicts  1 file, 1 text hunk, 3 lines                                                                                                                              │
│ Status     open                                                                                                                                                      │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ [=mel:7] Add Mel                                                                                                                                                      │
├──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ● Revision [=p3                                   ] with range [=alan][=alan_tail                     ]..[=mel                                  ] by alice (you) now │
╰──────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```
