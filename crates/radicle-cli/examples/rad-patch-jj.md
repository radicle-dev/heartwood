The scenario in this file is a variation of the one in `rad-patch.md`,
but uses Jujutsu.

```
$ touch REQUIREMENTS
$ jj describe --message "Define power requirements"
$ jj status
Working copy changes:
A REQUIREMENTS
Working copy  (@) : [jj{8}=:change] [base16{8}=:head] Define power requirements
Parent commit (@-): [jj{8}=:parent_change] [base16{8}=:base] master master@rad | Second commit
```

```
$ jj new
```

Just making sure that Git sees the Change ID…

```
$ git cat-file commit [=head]
tree [..]
parent [=base][base16{32}=:base_tail]
author Test User <test.user@example.com> 981147906 +0700
committer Test User <test.user@example.com> 981147906 +0700
change-id [=change][..]

Define power requirements
```

As of 2025-05 we can't use `jj` to do push with options directly, see:

 - <https://github.com/jj-vcs/jj/issues/4075>
 - <https://github.com/jj-vcs/jj/pull/2098>

However, since we initialized Jujutsu to colocate with Git, we can just use
Git to push.

``` (stderr)
$ git push rad -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

It will now be listed as one of the open patches.

```
$ rad patch
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Define power requirements  alice   (you)  -        [=head:7]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```

Let's also create a bookmark for it.

```
$ jj bookmark create flux-capacitor-power
```

```
$ rad patch show [=id:7] -p
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=head][base16{32}=:head_tail          ]      │
│ Base       [=base][=base_tail                     ]      │
│ Target     master                                        │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=head:7] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=head:7] by alice (you) now │
╰──────────────────────────────────────────────────────────╯

commit [=head][=head_tail]
Author: Test User <test.user@example.com>
Date:   Sat Feb 3 04:05:06 2001 +0700

    Define power requirements

diff --git a/REQUIREMENTS b/REQUIREMENTS
new file mode 100644
index 0000000..[base16{7}=:empty]

```
