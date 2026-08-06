Well known COBs, for example issues and patches, can not only be showed via porcelain commands such as
`rad issue show` and `rad patch show`, but also using the plumbing command `rad cob show`.
While humans likely prefer to use `rad issue show` and `rad patch show`, this command makes integration
with other software components easier.

First create an issue.

```
$ rad issue --no-announce open --title "spice harvester broken" --description "Fremen have attacked, maybe we went too far?"
╭──────────────────────────────────────────────────╮
│ Title   spice harvester broken                   │
│ Issue   [oid=:issue                            ] │
│ Author  alice (you)                              │
│ Status  open                                     │
│                                                  │
│ Fremen have attacked, maybe we went too far?     │
╰──────────────────────────────────────────────────╯
```

The issue is now listed under our project.

```
$ rad issue list
╭─────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title                    Author           Labels   Assignees   Opened │
├─────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=issue:7]   spice harvester broken   alice    (you)                        now    │
╰─────────────────────────────────────────────────────────────────────────────────────╯
```

Let's create a patch, too.

```
$ git checkout -b spice-harvester-broken
$ touch TREATY.md
$ git add TREATY.md
$ git commit -v -m "Start drafting peace treaty"
[spice-harvester-broken [base16{7}=:head]] Start drafting peace treaty
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 TREATY.md
$ git push rad -o patch.message="Start drafting peace treaty" -o patch.message="See details." HEAD:refs/patches
```

Patch can be listed.

```
$ rad patch
╭───────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                        Author         Reviews  Head     +   -   Updated  Labels │
├───────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [base16{7}=:patch]  Start drafting peace treaty  alice   (you)  -        [=head]  +0  -0  now             │
╰───────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Both issue and patch COBs can be listed.

```
$ rad inspect
[rid=:repo]
$ rad cob list --repo [=repo] --type xyz.radicle.issue
[=issue]
$ rad cob list --repo [=repo] --type xyz.radicle.patch
[=patch][base16{33}=:patch_tail]
```

We can show the issue COB.

```
$ rad cob show --repo [=repo] --type xyz.radicle.issue --object [=issue]
{"assignees":[],"title":"spice harvester broken","state":{"status":"open"},"labels":[],"thread":{"comments":{"[=issue]":{"author":"[=alice]","reactions":[],"resolved":false,"body":"Fremen have attacked, maybe we went too far?","edits":[{"author":"[=alice]","timestamp":1671125284000,"body":"Fremen have attacked, maybe we went too far?","embeds":[]}]}},"timeline":["[=issue]"]}}
```

We can show the patch COB too.

```
$ rad cob show --repo [=repo] --type xyz.radicle.patch --object [=patch][=patch_tail]
{"title":"Start drafting peace treaty","author":{"id":"did:key:[=alice]"},"state":{"status":"open"},"target":"delegates","labels":[],"merges":{},"revisions":{"[=patch][=patch_tail]":{"id":"[=patch][=patch_tail]","author":{"id":"did:key:[=alice]"},"description":[{"author":"[=alice]","timestamp":1671125284000,"body":"See details.","embeds":[]}],"base":"[oid=:base]","oid":"[=head][base16{33}=:head_tail]","discussion":{"comments":{},"timeline":[]},"reviews":{},"timestamp":1671125284000,"resolves":[],"reactions":[]}},"assignees":[],"timeline":["[=patch][=patch_tail]"],"reviews":{}}
```

Finally let's update the issue and see the output of `rad cob show` also changes.

```
$ rad issue --no-announce label [=issue:7] --add bug
$ rad cob show --repo [=repo] --type xyz.radicle.issue --object [=issue]
{"assignees":[],"title":"spice harvester broken","state":{"status":"open"},"labels":["bug"],"thread":{"comments":{"[=issue]":{"author":"[=alice]","reactions":[],"resolved":false,"body":"Fremen have attacked, maybe we went too far?","edits":[{"author":"[=alice]","timestamp":1671125284000,"body":"Fremen have attacked, maybe we went too far?","embeds":[]}]}},"timeline":["[=issue]"]}}
```
