The `rad cob` command provides a subcommand, `log`, for inspecting the
operations of a COB.

To demonstrate, we will first create an issue and interact with it:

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
$ rad issue react [=issue] --to [=issue] --emoji ✨ --no-announce
$ rad issue comment [=issue] --message "Max power!" --no-announce
╭─────────────────────────╮
│ alice (you) now [base16{7}=:note] │
│ Max power!              │
╰─────────────────────────╯
$ rad issue assign [=issue] --add did:key:z6Mkt67GdsW7715MEfRuP4pSZxJRJh6kj6Y48WRqVv4N1tRk --no-announce
```

Now, let's see the list of operations using `rad cob log`:

```
$ rad inspect
[rid=:repo]
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue]
commit   [oid=:assign]
resource [oid=:identity]
parent   [=note][base16{33}=:note_tail]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "assign",
      "assignees": [
        "did:key:["z6Mkt67GdsW7715MEfRuP4pSZxJRJh6kj6Y48WRqVv4N1tRk"=:bob]"
      ]
    }

commit   [=note][=note_tail]
resource [=identity]
parent   [oid=:react]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Max power!",
      "replyTo": "[=issue]"
    }

commit   [=react]
resource [=identity]
parent   [=issue]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment.react",
      "id": "[=issue]",
      "reaction": "✨",
      "active": true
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

We can also limit the range of operations, using the `--from` and `--until`
options. We will need some commit revisions to use for those options, so let's
look at what those revision are by using `rad cob log`:

```
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue]
commit   [=assign]
resource [=identity]
parent   [=note][=note_tail]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "assign",
      "assignees": [
        "did:key:[=bob]"
      ]
    }

commit   [=note][=note_tail]
resource [=identity]
parent   [=react]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Max power!",
      "replyTo": "[=issue]"
    }

commit   [=react]
resource [=identity]
parent   [=issue]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment.react",
      "id": "[=issue]",
      "reaction": "✨",
      "active": true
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

If we provide only the `--from` option, the operations we get back start from that
revision and go until the end:

```
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue] --from [=note][=note_tail]
commit   [=assign]
resource [=identity]
parent   [=note][=note_tail]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "assign",
      "assignees": [
        "did:key:[=bob]"
      ]
    }

commit   [=note][=note_tail]
resource [=identity]
parent   [=react]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Max power!",
      "replyTo": "[=issue]"
    }

```

Conversely, if we provide only the `--until` option, the operations we get back
start from the beginning and stop at that revision:

```
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue] --until [=react]
commit   [=react]
resource [=identity]
parent   [=issue]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment.react",
      "id": "[=issue]",
      "reaction": "✨",
      "active": true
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

Finally, if we provide both, we get back that exact range:

```
$ rad cob log --repo [=repo] --type xyz.radicle.issue --object [=issue] --from [=react] --until [=note][=note_tail]
commit   [=note][=note_tail]
resource [=identity]
parent   [=react]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment",
      "body": "Max power!",
      "replyTo": "[=issue]"
    }

commit   [=react]
resource [=identity]
parent   [=issue]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "comment.react",
      "id": "[=issue]",
      "reaction": "✨",
      "active": true
    }

```
