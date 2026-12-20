Now, let's add a bob as a new remote:

```
$ rad remote add did:key:[=bob] --name bob --no-sync
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
```

Now, we can see that there is a new remote in the list of remotes:

```
$ rad remote list
bob [=bob] (fetch)
rad (canonical upstream)                             (fetch)
rad [=alice] (push)
```

You can see both `bob` and `rad` as remotes.  The `rad` remote is our personal
remote of the project.

We can now see the remote-tracking branch that was setup:

```
$ git branch -r -v
  bob/master [base16{7}=:base] Second commit
  rad/master [=base] Second commit
```

When we're finished with the `bob` remote, we can remove it:

```
$ rad remote rm bob
✓ Remote `bob` removed
$ git branch -r -v
  rad/master [=base] Second commit
```

Now, add another time `bob` but without specify the `name`, so we should be
able to fetch the node alias from our db!

```
$ rad remote add did:key:[=bob] --no-sync
✓ Remote bob@[=bob] added
✓ Remote-tracking branch bob@[=bob]/master created for [=bob]
```

We can also use `rad remote` to list all the remotes that are
available in the repository by using the `--untracked` flag:

```
$ rad remote --untracked
eve did:key:[=eve]
```

If we use `--all`, then we can see all the remotes that we have
created in the working copy, followed by all the available remotes:

```
$ rad remote --all
bob@[=bob] [=bob] (fetch)
rad                                                  (canonical upstream)                             (fetch)
rad                                                  [=alice] (push)

eve did:key:[=eve]
```

As we can see, we have also have another remote namespace `eve`, so
let's add them to our set of working copy remotes:

```
$ rad remote add did:key:[=eve] --name eve --no-sync
✓ Remote eve added
✓ Remote-tracking branch eve/master created for [=eve]
```

After adding `eve`'s remote, we no longer see any entries that are
untracked:

```
$ rad remote --all
bob@[=bob] [=bob] (fetch)
eve                                                  [=eve] (fetch)
rad                                                  (canonical upstream)                             (fetch)
rad                                                  [=alice] (push)
```

