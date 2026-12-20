# Using `git push` to open patches

Let's checkout a branch, make a commit and push to the magic ref `refs/patches`.
When we push to this ref, a patch is created from our commits.

``` (stderr) RAD_HINT=1
$ git checkout -b feature/1
Switched to a new branch 'feature/1'
$ git commit -a -m "Add things" -q --allow-empty
$ git push -o patch.message="Add things #1" -o patch.message="See commits for details." rad HEAD:refs/patches
✓ Patch [oid=:p1] opened
hint: to update, run `git push` or `git push rad --force-with-lease HEAD:patches/[=p1]`
hint: offline push, your node is not running
hint: to sync with the network, run `rad node start`
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

We can see a patch was created:

```
$ rad patch show [=p1]
╭──────────────────────────────────────────────────────────╮
│ Title     Add things #1                                  │
│ Patch     [=p1                                   ]       │
│ Author    alice (you)                                    │
│ Head      [oid=:h1                               ]       │
│ Base      [..                                    ]       │
│ Target    master                                         │
│ Branches  feature/1                                      │
│ Commits   ahead 1, behind 0                              │
│ Status    open                                           │
│                                                          │
│ See commits for details.                                 │
├──────────────────────────────────────────────────────────┤
│ [=h1:7] Add things                                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p1:7] @ [..   ]..[=h1:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

If we check our local branch, we can see its upstream is set to track a remote
branch associated with this patch:

```
$ git branch -vv
* feature/1 [=h1:7] [rad/patches/[=p1]] Add things
  master    [base16{7}=:base] [rad/master] Second commit
```

Let's check that it's up to date with our local head:

```
$ git status --short --branch
## feature/1...rad/patches/[=p1]
$ git fetch
$ git push
```

And let's look at our local and remote refs:

```
$ git show-ref
[=h1] refs/heads/feature/1
[=base][base16{33}=:base_tail] refs/heads/master
[=base][=base_tail] refs/remotes/rad/master
[=h1] refs/remotes/rad/patches/[=p1]
```
```
$ git ls-remote rad://[=repo] 'refs/heads/patches/*'
[=h1]	refs/heads/patches/[=p1]
$ git ls-remote rad://[=repo]/[=alice] 'refs/cobs/*'
[oid=:identity]	refs/cobs/xyz.radicle.id/[=identity]
[=p1]	refs/cobs/xyz.radicle.patch/[=p1]
```

We can create another patch:

``` (stderr)
$ git checkout -b feature/2 -q master
$ git commit -a -m "Add more things" -q --allow-empty
$ git push rad HEAD:refs/patches
✓ Patch [oid=:p2] opened
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

We see both branches with upstreams now:

```
$ git branch -vv
  feature/1 [=h1:7] [rad/patches/[=p1]] Add things
* feature/2 [base16{7}=:more] [rad/patches/[=p2]] Add more things
  master    [=base] [rad/master] Second commit
```

And both patches:

```
$ rad patch
╭───────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title            Author         Reviews  Head     +   -   Updated  Labels │
├───────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=p1:7]  Add things #1    alice   (you)  -        [=h1:7]  +0  -0  now             │
│ ●  [=p2:7]  Add more things  alice   (you)  -        [=more]  +0  -0  now             │
╰───────────────────────────────────────────────────────────────────────────────────────╯
```

To update our patch, we simply push commits to the upstream branch:

```
$ git commit -a -m "Improve code" -q --allow-empty
```

``` (stderr)
$ git push rad
✓ Patch [=p2:7] updated to revision [oid=:v2]
To compare against your previous revision [=p2:7], run:

   git range-diff [=base][=base_tail] [=more][base16{33}=:more_tail] [oid=:improved]

To rad://[=repo]/[=alice]
   [=more]..[=improved:7]  feature/2 -> patches/[=p2]
```

This last `git push` worked without specifying an upstream branch despite the
local branch having a different name than the remote. This is because Radicle
configures repositories upon `rad init` with `push.default = upstream`:

```
$ git config --local --get push.default
upstream
```

This allows for pushing to the remote patch branch without using the full
`<src>:<dst>` syntax.

We can then see that the patch head has moved:

```
$ rad patch show [=p2:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Add more things                                │
│ Patch     [=p2                                   ]       │
│ Author    alice (you)                                    │
│ Head      [=improved                             ]       │
│ Base      [..                                    ]       │
│ Target    master                                         │
│ Branches  feature/2                                      │
│ Commits   ahead 2, behind 0                              │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=improved:7] Improve code                                     │
│ [=more] Add more things                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [..   ]..[=more] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=improved:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

And we can check that all the refs are properly updated in our repository:

```
$ git rev-parse HEAD
[=improved]
```

```
$ git status --short --branch
## feature/2...rad/patches/[=p2]
```

```
$ git rev-parse refs/remotes/rad/patches/[=p2]
[=improved]
$ git ls-remote rad://[=repo]/[=alice] refs/heads/patches/[=p2]
[=improved]	refs/heads/patches/[=p2]
```

## Force push

Sometimes, it's necessary to force-push a patch update. For example, if we amended
the commit and want the updated patch to reflect that.

Let's try.

```
$ git commit --amend -m "Amended commit" --allow-empty
[feature/2 [base16{7}=:amended]] Amended commit
 Date: [..]
```

Now let's push to the patch head.

``` (stderr) (fail)
$ git push
To rad://[=repo]/[=alice]
 ! [rejected]        feature/2 -> patches/[=p2] (non-fast-forward)
error: failed to push some refs to 'rad://[=repo]/[=alice]'
hint: [..]
hint: [..]
hint: [..]
hint: See the 'Note about fast-forwards' in 'git push --help' for details.
```

The push fails because it's not a fast-forward update. To remedy this, we can
use `--force-with-lease` (or `--force`) to force the update.

``` (stderr)
$ git push --force-with-lease
✓ Patch [=p2:7] updated to revision [oid=:v3]
To compare against your previous revision [=v2:7], run:

   git range-diff [=base][=base_tail] [=improved] [=amended][base16{33}=:amended_tail]

To rad://[=repo]/[=alice]
 + [=improved:7]...[=amended] feature/2 -> patches/[=p2] (forced update)
```

That worked. We can see the new revision if we call `rad patch show`:

```
$ rad patch show [=p2:7]
╭──────────────────────────────────────────────────────────╮
│ Title     Add more things                                │
│ Patch     [=p2                                   ]       │
│ Author    alice (you)                                    │
│ Head      [=amended][=amended_tail               ]       │
│ Base      [..                                    ]       │
│ Target    master                                         │
│ Branches  feature/2                                      │
│ Commits   ahead 2, behind 0                              │
│ Status    open                                           │
├──────────────────────────────────────────────────────────┤
│ [=amended] Amended commit                                   │
│ [=more] Add more things                                  │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=p2:7] @ [..   ]..[=more] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=improved:7] by alice (you) now │
│ ↑ Revision [=v3:7] @ [..   ]..[=amended] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

## Detached HEAD

In some cases, we may be creating patches from a detached HEAD state, but we
still want to have a tracking branch. We can do this using the `patch.branch`
option.

```
$ git commit --allow-empty -m "Going into detached HEAD"
[feature/2 [base16{7}=:detached]] Going into detached HEAD
```

``` (stderr)
$ git checkout [=detached]
Note: switching to '[=detached]'.

You are in 'detached HEAD' state. You can look around, make experimental
changes and commit them, and you can discard any commits you make in this
state without impacting any branches by switching back to a branch.

If you want to create a new branch to retain commits you create, you may
do so (now or later) by using -c with the switch command. Example:

  git switch -c <new-branch-name>

Or undo this operation with:

  git switch -

Turn off this advice by setting config variable advice.detachedHead to false

HEAD is now at [=detached] Going into detached HEAD
$ git push rad HEAD:refs/patches -o patch.branch
✓ Patch [oid=:p3] opened
✓ Branch patches/[=p3] created
hint: to update, run `git push rad patches/[=p3]`
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

The default name used for the branch is `patches/<patch id>`. So let's checkout
the branch and push a new revision:

``` (stderr)
$ git checkout patches/[=p3]
Switched to branch 'patches/[=p3]'
$ git commit --allow-empty -m "Pushing new revision"
$ git push rad
✓ Patch [=p3:7] updated to revision [oid=:update]
To compare against your previous revision [=p3:7], run:

   git range-diff [..] [..] [..]

To rad://[=repo]/[=alice]
   [=detached]..[base16{7}=:revision]  patches/[=p3] -> patches/[=p3]
```

However, we also allow you to name the branch yourself:

``` (stderr)
$ git checkout [=detached] -q
$ git push rad HEAD:refs/patches -o patch.branch='feature/3'
✓ Patch [oid=:p4] opened
✓ Branch feature/3 created
hint: to update, run `git push rad feature/3`
To rad://[=repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Let's checkout this branch and also push a new revision:

``` (stderr)
$ git checkout feature/3
Switched to branch 'feature/3'
$ git commit --allow-empty -m "Pushing new revision"
$ git push rad
✓ Patch [=p4:7] updated to revision [oid=:named_update]
To compare against your previous revision [=p4:7], run:

   git range-diff [..] [..] [..]

To rad://[=repo]/[=alice]
   [=detached]..[=revision]  feature/3 -> patches/[=p4]
```

## Empty patch

If we try to open a patch without making any changes to our base branch (`master`),
we should get an error:

``` (stderr) (fail)
$ git push rad master:refs/patches
warn: attempted to create a patch using the commit [=base][=base_tail], but this commit is already included in the base branch
To rad://[=repo]/[=alice]
 ! [remote rejected] master -> refs/patches (patch commits are already included in the base branch)
error: failed to push some refs to 'rad://[=repo]/[=alice]'
```
