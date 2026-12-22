Back to being the project maintainer.

Changes have been proposed by another peer via a Radicle patch. To track
changes from another peer, we must first follow them, and then create
a tracking branch in our working copy. The `rad remote add` command does all
of this.

```
$ rad remote add [=bob] --name bob --sync --fetch
✓ Follow policy updated for [=bob] (bob)
Fetching rad:[rid_key=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
✓ Remote bob added
✓ Remote-tracking branch bob/master created for [=bob]
```

The contributor's changes are now visible to us.

```
$ rad inbox --sort-by id
╭────────────────────────────────────────────────────────────────────────────╮
│ heartwood                                                                  │
├────────────────────────────────────────────────────────────────────────────┤
│ 001   ●   [base16{7}=:issue]   flux capacitor underpowered   issue   open   bob   now │
│ 002   ●   [base16{7}=:id]   Define power requirements     patch   open   bob   now │
╰────────────────────────────────────────────────────────────────────────────╯
$ git branch -r
  bob/patches/[=id][base16{33}=:id_tail]
  rad/master
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────────────╮
│ Title      Define power requirements                             │
│ Patch      [=id][=id_tail                         ]              │
│ Author     bob z6Mkt67…v4N1tRk                                   │
│ Head       [oid=:docs                             ]              │
│ Base       [..                                          ]        │
│ Target     master                                                │
│ Commits    ahead 2, behind 0                                     │
│ Conflicts  none                                                  │
│ Status     open                                                  │
│                                                                  │
│ See details.                                                     │
├──────────────────────────────────────────────────────────────────┤
│ [=docs:7] Add README, just for the fun                             │
│ [base16{7}=:reqs] Define power requirements                                │
├──────────────────────────────────────────────────────────────────┤
│ ● Revision [=id  ] @ [..   ]..[=reqs] by bob z6Mkt67…v4N1tRk now │
│ ↑ Revision [base16{7}=:v2] @ [..   ]..[=docs:7] by bob z6Mkt67…v4N1tRk now │
╰──────────────────────────────────────────────────────────────────╯
```

Wait! There's a mistake.  The REQUIREMENTS should be a markdown file.  Let's
quickly update the patch before incorporating the changes.  Updating it this
way will tell others about the corrections we needed before merging the
changes.

```
$ rad patch checkout [=id][=id_tail]
✓ Switched to branch patch/[=id] at revision [=v2]
✓ Branch patch/[=id] setup to track rad/patches/[=id][=id_tail]
$ git mv REQUIREMENTS REQUIREMENTS.md
$ git commit -m "Use markdown for requirements"
[patch/[=id] [base16{7}=:edit]] Use markdown for requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 rename REQUIREMENTS => REQUIREMENTS.md (100%)
```
``` (stderr)
$ git push rad -o no-sync -o patch.message="Use markdown for requirements"
✓ Patch [=id] updated to revision [oid=:v3]
To compare against your previous revision [=v2], run:

   git range-diff [oid=:base] [=docs] [=edit][base16{33}=:edit_tail]

To rad://[=repo]/[=alice]
 * [new branch]      patch/[=id] -> patches/[=id][=id_tail]
```

Great, all fixed up, lets accept and merge the code.

```
$ rad patch review [=id] --revision [=v3:7] --accept
✓ Patch [=id] accepted
✓ Synced with 1 seed(s)
$ git checkout master
Your branch is up to date with 'rad/master'.
$ git merge patch/[=id]
Updating [=base:7]..[=edit]
Fast-forward
 README.md       | 0
 REQUIREMENTS.md | 0
 2 files changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 README.md
 create mode 100644 REQUIREMENTS.md
```
``` (stderr)
$ git push rad master
✓ Patch [=id][=id_tail] merged at revision [=v3:7]
✓ Canonical reference refs/heads/master updated to target commit [=edit][=edit_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
   [=base:7]..[=edit]  master -> master
```

The patch is now merged and closed :).

```
$ rad patch show [=id]
╭──────────────────────────────────────────────────────────────────╮
│ Title      Define power requirements                             │
│ Patch      [=id][=id_tail                         ]              │
│ Author     bob z6Mkt67…v4N1tRk                                   │
│ Head       [=docs                                 ]              │
│ Base       [..                                          ]        │
│ Target     master                                                │
│ Commits    ahead 0, behind 1                                     │
│ Conflicts  none                                                  │
│ Status     merged                                                │
│                                                                  │
│ See details.                                                     │
├──────────────────────────────────────────────────────────────────┤
│ [=docs:7] Add README, just for the fun                             │
│ [=reqs] Define power requirements                                │
├──────────────────────────────────────────────────────────────────┤
│ ● Revision [=id  ] @ [..   ]..[=reqs] by bob z6Mkt67…v4N1tRk now │
│ ↑ Revision [=v2  ] @ [..   ]..[=docs:7] by bob z6Mkt67…v4N1tRk now │
│ ↑ Revision [=v3:7] @ [..   ]..[=edit] by alice (you) now         │
│   └─ ✓ accepted                       by alice (you) now         │
│   └─ ✓ merged                         by alice (you)             │
╰──────────────────────────────────────────────────────────────────╯
```

To publish our new state to the network, we simply push:

```
$ git push
```

Finally, we will close the issue that was opened for this
patch, marking it as solved:

```
$ rad issue state [=issue] --solved
✓ Issue [=issue] is now solved
✓ Synced with 1 seed(s)
```
