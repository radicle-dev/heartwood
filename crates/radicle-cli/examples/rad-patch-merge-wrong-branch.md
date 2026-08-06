# Merging patches into the wrong branch

First, we update the identity document to add a canonical reference rule for a new `accepted` branch.

```
$ rad id -q update --title "Add accepted branch" --payload xyz.radicle.crefs rules '{ "refs/heads/accepted": { "threshold": 1, "allow": "delegates" } }'
[oid=:rules]
```

Now, let's create the `accepted` branch and push it:

``` (stderr)
$ git checkout -b accepted
Switched to a new branch 'accepted'
```
```
$ git commit --allow-empty -m "Initialize accepted branch"
[accepted [base16{7}=:start]] Initialize accepted branch
```
``` (stderr)
$ git push rad accepted
✓ Canonical reference refs/heads/accepted updated to target commit [=start][base16{33}=:start_tail]
To rad://[rid_key=:repo]/[=alice]
 * [new branch]      accepted -> accepted
```

Next, we create a feature branch and open a patch targeting `accepted`.

``` (stderr)
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
$ touch FEATURE.md
$ git add FEATURE.md
```
```
$ git commit -m "Add new feature"
[feature/1 [base16{7}=:head]] Add new feature
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 FEATURE.md
```
``` (stderr)
$ git push -o patch.message="Add new feature" -o patch.target="refs/heads/accepted" rad HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Now, Alice accidentally merges the feature into the `master` branch instead of `accepted`.

``` (stderr)
$ git checkout master
Switched to branch 'master'
```
```
$ git merge feature/1
Updating [base16{7}=:base]..[=head]
Fast-forward
 FEATURE.md | 0
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 FEATURE.md
```
``` (stderr)
$ git push rad master
✓ Canonical reference refs/heads/master updated to target commit [=head][base16{33}=:head_tail]
To rad://[=repo]/[=alice]
   [=base]..[=head]  master -> master
```

Because the patch was explicitly targeted for `accepted`, it should remain open.

```
$ rad patch list --merged
Nothing to show.
```
```
$ rad patch list --open
╭───────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title            Author         Reviews  Head     +   -   Updated  Labels │
├───────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Add new feature  alice   (you)  -        [=head]  +0  -0  now             │
╰───────────────────────────────────────────────────────────────────────────────────────╯
```
