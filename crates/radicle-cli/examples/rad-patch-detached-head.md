To ensure that we can handle diverse workflows, we also allow patches to be
opened when we're in the infamous 'detached HEAD' state.

First, we will enter this state by using `git checkout` on a commit object:

``` (stderr) RAD_HINT=1
$ git checkout f2de534b5e81d7c6e2dcaf58c3dd91573c0a0354
Note: switching to 'f2de534b5e81d7c6e2dcaf58c3dd91573c0a0354'.

You are in 'detached HEAD' state. You can look around, make experimental
changes and commit them, and you can discard any commits you make in this
state without impacting any branches by switching back to a branch.

If you want to create a new branch to retain commits you create, you may
do so (now or later) by using -c with the switch command. Example:

  git switch -c <new-branch-name>

Or undo this operation with:

  git switch -

Turn off this advice by setting config variable advice.detachedHead to false

HEAD is now at f2de534 Second commit
```

Now, we can create a commit on top of this and create a patch, as usual:

``` (stderr) RAD_HINT=1
$ git commit -a -m "Add things" -q --allow-empty
$ git push -o patch.message="Add things #1" -o patch.message="See commits for details." rad HEAD:refs/patches
✓ Patch 6035d2f582afbe01ff23ea87528ae523d76875b6 opened
hint: offline push, your node is not running
hint: to sync with the network, run `rad node start`
To rad://z42hL2jL4XNk6K8oHQaSWfMgCL7ji/z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi
 * [new reference]   HEAD -> refs/patches
```

Note that there will be no upstream branch, since we did not have a branch to
set an upstream for in the first place!

We can also update the patch without leaving this state. First, we make another
commit and push it to the `rad` remote, without updating the patch:

```
$ git commit -q -m "Add more things" --allow-empty
$ git push rad HEAD:refs/heads/more-things
```

Then, we update the patch to the current `HEAD` with `rad patch update`:

```
$ rad patch update 6035d2f582afbe01ff23ea87528ae523d76875b6 -m "Add more things" --no-announce
7e9149d25cf87b52cceed05024814674cfdc66d4
```

The patch now has a second revision, which points to the new commit:

```
$ rad patch show 6035d2f582afbe01ff23ea87528ae523d76875b6
╭──────────────────────────────────────────────────────────╮
│ Title    Add things #1                                   │
│ Patch    6035d2f582afbe01ff23ea87528ae523d76875b6        │
│ Author   alice (you)                                     │
│ Head     b94a8351e4153eddd7467032a5ec720a68e30eff        │
│ Base     f2de534b5e81d7c6e2dcaf58c3dd91573c0a0354        │
│ Target   master                                          │
│ Commits  ahead 2, behind 0                               │
│ Status   open                                            │
│                                                          │
│ See commits for details.                                 │
├──────────────────────────────────────────────────────────┤
│ b94a835 Add more things                                  │
│ 42d894a Add things                                       │
├──────────────────────────────────────────────────────────┤
│ ● Revision 6035d2f @ f2de534..42d894a by alice (you) now │
│ ↑ Revision 7e9149d @ f2de534..b94a835 by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
