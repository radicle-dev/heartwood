With an explorer template that does not contain `$host`, `rad init` prints a
link after syncing to any node, without preferred seeds.

```
$ rad init --name heartwood --description "Radicle Heartwood Protocol & Stack" --no-confirm --public --scope followed

Initializing public Radicle 👾 repository in [..]

✓ Repository heartwood created.

Your Repository ID (RID) is rad:z3Rry7rpdWuGpfjPYGzdJKQADsoNW
You can show it any time by running `rad .` from this directory.

✓ Repository successfully synced to z6MknSLrJoTcukLrE435hVNQT4JUhbvWLX4kUzqkEStBU8Vi
✓ Repository successfully synced to 1 node(s).

Your repository has been synced to the network and is now discoverable by peers.
View it in your browser at:

    https://explorer.example.com/nodes/seed.example.com/rad:z3Rry7rpdWuGpfjPYGzdJKQADsoNW

To push changes, run `git push`.
```
