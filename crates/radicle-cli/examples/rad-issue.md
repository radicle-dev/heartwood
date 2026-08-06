Project 'todo' items are called 'issue's.  They can be inspected and modified
using the 'issue' subcommand.

Let's say the new car you are designing with your peers has a problem with its flux capacitor.

```
$ rad issue --no-announce open --title "flux capacitor underpowered" --description "Flux capacitor power requirements exceed current supply"
╭─────────────────────────────────────────────────────────╮
│ Title   flux capacitor underpowered                     │
│ Issue   [oid=:id                               ]        │
│ Author  alice (you)                                     │
│ Status  open                                            │
│                                                         │
│ Flux capacitor power requirements exceed current supply │
╰─────────────────────────────────────────────────────────╯
```

The issue is now listed under our project.

```
$ rad issue list
╭──────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title                         Author           Labels   Assignees   Opened │
├──────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=id:7]   flux capacitor underpowered   alice    (you)                        now    │
╰──────────────────────────────────────────────────────────────────────────────────────────╯
```

Show the issue information issue.

```
$ rad issue show [=id:7]
╭─────────────────────────────────────────────────────────╮
│ Title   flux capacitor underpowered                     │
│ Issue   [=id                                   ]        │
│ Author  alice (you)                                     │
│ Status  open                                            │
│                                                         │
│ Flux capacitor power requirements exceed current supply │
╰─────────────────────────────────────────────────────────╯
```


Great! Now we've documented the issue for ourselves and others.

Just like with other project management systems, the issue can be
labeled and assigned to others to work on. This is to ensure work is
not duplicated.

Let's assign ourselves to this one, this is to ensure work is not
duplicated. While we're at it, let's add a label.

```
$ rad issue --no-announce assign [=id:7] --add did:key:[=alice]
$ rad issue --no-announce label [=id:7] --add good-first-issue
```

It will now show in the list of issues assigned to us, along with the new label.

```
$ rad issue list --assigned
╭────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title                         Author           Labels             Assignees   Opened │
├────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=id:7]   flux capacitor underpowered   alice    (you)   good-first-issue   alice       now    │
╰────────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Note: this can always be undone with the `unassign` subcommand.

```
$ rad issue --no-announce assign [=id:7] --delete did:key:[=alice]
```

Great, now we have communicated to the world about our car's defect.

But wait! We've found an important detail about the car's power requirements.
It will help whoever works on a fix.

```
$ rad issue -q --no-announce comment [=id] --message 'The flux capacitor needs 1.21 Gigawatts'
[oid=:c1]
$ rad issue -q --no-announce comment [=id] --reply-to [=c1] --message 'More power!'
[oid=:c2]
```

We can see our comments by showing the issue:

```
$ rad issue show [=id]
╭─────────────────────────────────────────────────────────╮
│ Title   flux capacitor underpowered                     │
│ Issue   [=id                                   ]        │
│ Author  alice (you)                                     │
│ Labels  good-first-issue                                │
│ Status  open                                            │
│                                                         │
│ Flux capacitor power requirements exceed current supply │
├─────────────────────────────────────────────────────────┤
│ alice (you) now [=c1:7]                                 │
│                                                         │
│ The flux capacitor needs 1.21 Gigawatts                 │
├─────────────────────────────────────────────────────────┤
│ alice (you) now [=c2:7]                                 │
│                                                         │
│ More power!                                             │
╰─────────────────────────────────────────────────────────╯
```

We can also edit a comment:

```
$ rad issue comment [=id:7] --edit [=c2:7] -m "Even more power!"
╭─────────────────────────╮
│ alice (you) now [=c2:7] │
│ Even more power!        │
╰─────────────────────────╯
```
