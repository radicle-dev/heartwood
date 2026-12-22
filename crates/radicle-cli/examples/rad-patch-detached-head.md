To ensure that we can handle diverse workflows, we also allow patches to be
opened when we're in the infamous 'detached HEAD' state.

First, we will enter this state by using `git checkout` on a commit object:

```
$ git rev-parse HEAD
[oid=:base]
```

``` (stderr) RAD_HINT=1
$ git checkout [=base]
HEAD is now at [=base:7] Second commit
```

Now, we can create a commit on top of this and create a patch, as usual:

``` (stderr) RAD_HINT=1
$ git commit -a -m "Add things" -q --allow-empty
$ git push -o patch.message="Add things #1" -o patch.message="See commits for details." rad HEAD:refs/patches
✓ Patch [oid=:p1] opened
hint: offline push, your node is not running
hint: to sync with the network, run `rad node start`
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

Note that there will be no upstream branch, since we did not have a branch to
set an upstream for in the first place!
