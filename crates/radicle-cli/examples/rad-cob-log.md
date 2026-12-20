Handle arbitrary COBs.

First create an issue.

```
$ rad issue open --title "flux capacitor underpowered" --description "Flux capacitor power requirements exceed current supply" --no-announce
╭─────────────────────────────────────────────────────────╮
│ Title   flux capacitor underpowered                     │
│ Issue   [oid=:issue                            ]        │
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
│ ●   [=issue:7]   flux capacitor underpowered   alice    (you)                        now    │
╰──────────────────────────────────────────────────────────────────────────────────────────╯
```

Let's create a patch, too.

```
$ git checkout -b flux-capacitor-power
$ touch REQUIREMENTS
$ git add REQUIREMENTS
$ git commit -v -m "Define power requirements"
[flux-capacitor-power [base16{7}=:reqs]] Define power requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
$ git push rad -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
```

Patch can be listed.

```
$ rad patch
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [base16{7}=:id]  Define power requirements  alice   (you)  -        [=reqs]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Both issue and patch COBs can be listed.

```
$ rad inspect
[rid=:repo]
$ rad cob list --repo [=repo] --type xyz.radicle.issue
[=issue]
$ rad cob list --repo [=repo] --type xyz.radicle.patch
[=id][base16{33}=:id_tail]
```

We can look at the issue COB.

```
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue]
commit   [=issue]
resource [oid=:identity]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Flux capacitor power requirements exceed current supply"
    }

    {
      "type": "edit",
      "title": "flux capacitor underpowered"
    }

```

We can look at the patch COB too.

```
$ rad cob log --repo [=repo] --type xyz.radicle.patch --object [=id][=id_tail]
commit   [=id][=id_tail]
resource [=identity]
rel      [oid=:base]
rel      [=reqs][base16{33}=:reqs_tail]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "revision",
      "description": "See details.",
      "base": "[=base]",
      "oid": "[=reqs][=reqs_tail]"
    }

    {
      "type": "edit",
      "title": "Define power requirements",
      "target": "delegates"
    }

```

Finally let's updated the issue and see the `parent` header:

```
$ rad issue label [=issue:7] --add bug --no-announce
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue]
commit   [oid=:label]
resource [=identity]
parent   [=issue]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "label",
      "labels": [
        "bug"
      ]
    }

commit   [=issue]
resource [=identity]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Flux capacitor power requirements exceed current supply"
    }

    {
      "type": "edit",
      "title": "flux capacitor underpowered"
    }

```
