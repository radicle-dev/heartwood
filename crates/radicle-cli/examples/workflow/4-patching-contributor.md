When contributing to another's project, it is common for the contribution to be
of many commits and involve a discussion with the project's maintainer.  This is supported
via Radicle *patches*.

Here we give a brief overview for using patches in our hypothetical car
scenario.  It turns out instructions containing the power requirements were
missing from the project.

```
$ git checkout -b flux-capacitor-power
$ touch REQUIREMENTS
```

Here the instructions are added to the project's `REQUIREMENTS` for 1.21
gigawatts and committed with git.

```
$ git add REQUIREMENTS
$ git commit -v -m "Define power requirements"
[flux-capacitor-power [base16{7}=:reqs]] Define power requirements
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 REQUIREMENTS
```

Once the code is ready, we open a patch with our changes.

``` (stderr)
$ git push rad -o no-sync -o patch.message="Define power requirements" -o patch.message="See details." HEAD:refs/patches
✓ Patch [oid=:id] opened
To rad://[rid_key=:repo]/[=bob]
 * [new reference]   HEAD -> refs/patches
```

It will now be listed as one of the project's open patches.

```
$ rad patch
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●  ID       Title                      Author         Reviews  Head     +   -   Updated  Labels │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●  [=id:7]  Define power requirements  bob     (you)  -        [=reqs]  +0  -0  now             │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
$ rad patch show [=id]
╭────────────────────────────────────────────────────────╮
│ Title      Define power requirements                   │
│ Patch      [=id                                   ]    │
│ Author     bob (you)                                   │
│ Head       [=reqs][base16{33}=:reqs_tail          ]    │
│ Base       [..                                    ]    │
│ Target     master                                      │
│ Branches   flux-capacitor-power                        │
│ Commits    ahead 1, behind 0                           │
│ Conflicts  none                                        │
│ Status     open                                        │
│                                                        │
│ See details.                                           │
├────────────────────────────────────────────────────────┤
│ [=reqs] Define power requirements                      │
├────────────────────────────────────────────────────────┤
│ ● Revision [=id:7] @ [..   ]..[=reqs] by bob (you) now │
╰────────────────────────────────────────────────────────╯
```

We can also confirm that the patch branch is in storage:

```
$ git ls-remote rad://[=repo]/[=bob] refs/heads/patches/*
[=reqs][=reqs_tail]	refs/heads/patches/[=id]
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
``` (stderr) RAD_SOCKET=/dev/null
$ git push -o patch.message="Add README, just for the fun"
✓ Patch [=id:7] updated to revision [oid=:v2]
To compare against your previous revision [=id:7], run:

   git range-diff [oid=:base] [=reqs][=reqs_tail] [=docs][base16{33}=:docs_tail]

To rad://[=repo]/[=bob]
   [=reqs]..[=docs]  flux-capacitor-power -> patches/[=id]
```

And let's leave a quick comment for our team:

```
$ rad patch -q comment [=id] --message 'I cannot wait to get back to the 90s!'
[oid=:comment]
✓ Synced with 1 seed(s)
```
