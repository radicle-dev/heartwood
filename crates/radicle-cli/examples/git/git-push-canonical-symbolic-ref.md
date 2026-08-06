Bob has a weird name for a particular release in mind, and also wants to test
out symbolic references.

``` ~bob
$ cd heartwood
$ rad id update --title "Add canonical symbolic ref" --payload xyz.radicle.crefs symbolic '{ "refs/heads/foobar": "refs/heads/releases/foobaz" }'
✓ Identity revision [oid=:symbolic] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add canonical symbolic ref                                    │
│ Revision [=symbolic                             ]                      │
│ Parent   [oid=:branch_rules                     ]                      │
│ Blob     [oid=:blob                             ]                      │
│ Author   did:key:[=bob                                          ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=bob                                          ] bob   (you) │
│ ? did:key:[=alice                                        ] alice       │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,32 +1,35 @@
 {
   "payload": {
     "xyz.radicle.crefs": {
       "rules": {
         "refs/heads/releases/*": {
           "allow": [
             "did:key:[=bob]"
           ],
           "threshold": 1
         },
         "refs/tags/*": {
           "allow": "delegates",
           "threshold": 1
         },
         "refs/tags/qa/*": {
           "allow": "delegates",
           "threshold": 1
         }
+      },
+      "symbolic": {
+        "refs/heads/foobar": "refs/heads/releases/foobaz"
       }
     },
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]",
     "did:key:[=bob]"
   ],
   "threshold": 1
 }
```

Bob proceeds to push some commit to the branch that is targeted by the
symbolic reference. 

``` ~bob
$ git push -q rad master:releases/foobaz
```

Alice decides to play along with Bob's strange ideas and accepts the new
revision.

``` ~alice
$ rad sync -f
Fetching rad:[rid_key=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=bob]
$ rad id -q accept [=symbolic]
```

As usual, alice works on "master".

``` ~alice
$ git commit --allow-empty --message "Whew, new feature!"
[master [base16{7}=:feature]] Whew, new feature!
```

And updating the canonical reference for "master" also works as usual.

``` ~alice (stderr)
$ git push rad
✓ Canonical reference refs/heads/master updated to target commit [=feature][base16{33}=:feature_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
   [base16{7}=:base]..[=feature]  master -> master
```

Then, Alice is curious about the new symbolic reference.
She inspects the remote and sees that indeed a new branch named "main" now exists.

``` ~alice 
$ git ls-remote rad
[=feature][=feature_tail]	HEAD
[=base][base16{33}=:base_tail]	refs/heads/foobar
[=feature][=feature_tail]	refs/heads/master
[oid=:release]	refs/heads/releases/2
[=base][=base_tail]	refs/heads/releases/foobaz
[=base][=base_tail]	refs/tags/qa/v2.1
[oid=:hotfix]	refs/tags/v1.0-hotfix
[oid=:release_tag]	refs/tags/v2.0
```

Of course, she can also fetch it to her working copy as usual.

``` ~alice (stderr)
$ git fetch rad
From rad://[=repo]
 * [new branch]      foobar          -> rad/foobar
 * [new branch]      releases/2      -> rad/releases/2
 * [new branch]      releases/foobaz -> rad/releases/foobaz
 * [new tag]         qa/v2.1         -> rad/tags/qa/v2.1
 * [new tag]         qa/v2.1         -> qa/v2.1
```

Bob fetches Alice's changes.

``` ~bob
$ rad sync -f
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

And, sure enough, there is the new branch just as he wanted it.

``` ~bob (stderr)
$ git fetch rad
From rad://[=repo]
 * [new branch]      foobar     -> rad/foobar
   [=base]..[=feature]  master     -> rad/master
```

Note that neither Alice nor Bob pushed directly to "foobar".
