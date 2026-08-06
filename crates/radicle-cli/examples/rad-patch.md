When contributing to another's project, it is common for the contribution to be
of many commits and involve a discussion with the project's maintainer.  This is supported
via Radicle's patches.

Here we give a brief overview for using patches in our hypothetical car
scenario.  It turns out instructions containing the power requirements were
missing from the project.

```
$ git checkout -b flux-capacitor-power
$ touch REQUIREMENTS
```

Here the instructions are added to the project's README for 1.21 gigawatts and
commit the changes to git.

```
$ git add REQUIREMENTS
$ git commit -v -m "Define power requirements"
[flux-capacitor-power [base16{7}=:reqs]] Define power requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
```

Once the code is ready, we open (or create) a patch with our changes for the project.

``` (stderr)
$ git push rad -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=alice]
 * [new reference]   HEAD -> refs/patches
```

It will now be listed as one of the project's open patches.

```
$ rad patch
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Define power requirements  alice   (you)  -        [=reqs]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```
```
$ rad patch show [=id] -p
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Head       [=reqs][base16{33}=:reqs_tail          ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   flux-capacitor-power                          │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=reqs] by alice (you) now │
╰──────────────────────────────────────────────────────────╯

commit [=reqs][=reqs_tail]
Author: radicle <radicle@localhost>
Date:   Thu Dec 15 17:28:04 2022 +0000

    Define power requirements

diff --git a/REQUIREMENTS b/REQUIREMENTS
new file mode 100644
index 0000000..[base16{7}=:empty]

```

We can also list only patches that we've authored.

```
$ rad patch list --authored
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Define power requirements  alice   (you)  -        [=reqs]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```

We can also see that it set an upstream for our patch branch:
```
$ git branch -vv
* flux-capacitor-power [=reqs] [rad/patches/[=id]] Define power requirements
  master               [base16{7}=:base] [rad/master] Second commit
```

We can also label patches as well as assign DIDs to the patch to help
organise your workflow:

```
$ rad patch --no-announce label [=id:7] --add fun
$ rad patch --no-announce assign [=id:7] --add did:key:[=alice]
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Labels     fun                                           │
│ Head       [=reqs][=reqs_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   flux-capacitor-power                          │
│ Commits    ahead 1, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=reqs] by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```

Wait, let's add a README too! Just for fun.

```
$ touch README.md
$ git add README.md
$ git commit --message "Add README, just for the fun"
[flux-capacitor-power [base16{7}=:docs]] Add README, just for the fun
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 README.md
```
``` (stderr)
$ git push rad -o patch.message="Add README, just for the fun"
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [=base][base16{33}=:base_tail] [=reqs][=reqs_tail] [=docs][base16{33}=:docs_tail]

To rad://[=repo]/[=alice]
   [=reqs]..[=docs]  flux-capacitor-power -> patches/[=id]
```

And let's leave a quick comment for our team:

```
$ rad patch --no-announce comment [=id:7] --message 'I cannot wait to get back to the 90s!'
╭───────────────────────────────────────╮
│ alice (you) now [base16{7}=:note]               │
│ I cannot wait to get back to the 90s! │
╰───────────────────────────────────────╯
$ rad patch -q --no-announce comment [=id:7] --message 'My favorite decade!' --reply-to [=note]
[oid=:reply]
```

If we realize we made a mistake in the comment, we can go back and edit it:

```
$ rad patch --no-announce comment [=id:7] --edit [=note] --message 'I cannot wait to get back to the 80s!'
╭───────────────────────────────────────╮
│ alice (you) now [=note]               │
│ I cannot wait to get back to the 80s! │
╰───────────────────────────────────────╯
```

And if we really made a mistake, then we can redact the comment entirely:

```
$ rad patch --no-announce comment [=id:7] --redact [=reply:7]
✓ Redacted comment [=reply]
```

Now, let's checkout the patch that we just created:

```
$ rad patch checkout [=id:7]
✓ Switched to branch patch/[=id:7] at revision [=v2:7]
✓ Branch patch/[=id:7] setup to track rad/patches/[=id]
```

We can also add a review verdict as such:

```
$ rad patch --no-announce review [=id:7] --accept --no-message
✓ Patch [=id:7] accepted
```

Showing the patch list now will reveal the favorable verdict:

```
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Labels     fun                                           │
│ Head       [=docs][=docs_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   flux-capacitor-power, patch/[=id:7]           │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ See details.                                             │
├──────────────────────────────────────────────────────────┤
│ [=docs] Add README, just for the fun                     │
│ [=reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=reqs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=docs] by alice (you) now │
│   └─ ✓ accepted                       by alice (you) now │
╰──────────────────────────────────────────────────────────╯
$ rad patch list
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Define power requirements  alice   (you)  ✓        [=docs]  +0  -0  now      fun    │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```

If you make a mistake on the patch description, you can always change it!

```
$ rad patch --no-announce edit [=id:7] --message "Define power requirements" --message "Add requirements file"
$ rad patch show [=id:7]
╭──────────────────────────────────────────────────────────╮
│ Title      Define power requirements                     │
│ Patch      [=id                                   ]      │
│ Author     alice (you)                                   │
│ Labels     fun                                           │
│ Head       [=docs][=docs_tail                     ]      │
│ Base       [..                                    ]      │
│ Target     master                                        │
│ Branches   flux-capacitor-power, patch/[=id:7]           │
│ Commits    ahead 2, behind 0                             │
│ Conflicts  none                                          │
│ Status     open                                          │
│                                                          │
│ Add requirements file                                    │
├──────────────────────────────────────────────────────────┤
│ [=docs] Add README, just for the fun                     │
│ [=reqs] Define power requirements                        │
├──────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=reqs] by alice (you) now │
│ ↑ Revision [=v2:7] @ [..   ]..[=docs] by alice (you) now │
│   └─ ✓ accepted                       by alice (you) now │
╰──────────────────────────────────────────────────────────╯
```
