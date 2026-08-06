``` ~alice
$ rad id update --title "Add canonical branch for releases" --payload xyz.radicle.crefs rules '{ "refs/heads/releases/*": { "threshold": 1, "allow": [ "did:key:[=bob]" ] }, "refs/tags/*": { "threshold": 1, "allow": "delegates" }, "refs/tags/qa/*": { "threshold": 1, "allow": "delegates" }}'
✓ Identity revision [oid=:branch_rules] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add canonical branch for releases                             │
│ Revision [=branch_rules                         ]                      │
│ Parent   [oid=:update                           ]                      │
│ Blob     [oid=:parent                           ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ? did:key:[=bob                                          ] bob         │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,26 +1,32 @@
 {
   "payload": {
     "xyz.radicle.crefs": {
       "rules": {
+        "refs/heads/releases/*": {
+          "allow": [
+            "did:key:[=bob]"
+          ],
+          "threshold": 1
+        },
         "refs/tags/*": {
           "allow": "delegates",
-          "threshold": 2
+          "threshold": 1
         },
         "refs/tags/qa/*": {
           "allow": "delegates",
           "threshold": 1
         }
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

``` ~bob
$ cd heartwood
$ rad sync -f
Fetching rad:[rid_key=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
$ rad id -q accept [=branch_rules]
```

Bob immediately pushes a branch that matches the rule, thus populating and
modifying the canonical namespace.

``` ~bob
$ git checkout -b releases/2
$ git commit --allow-empty --message "Release notes for version 2"
[releases/2 [base16{7}=:release]] Release notes for version 2
```

``` ~bob (stderr)
$ git push -u rad releases/2
✓ Canonical reference refs/heads/releases/2 updated to target commit [=release][base16{33}=:release_tail]
✓ Synced with 1 seed(s)
To rad://[=repo]/[=bob]
 * [new branch]      releases/2 -> releases/2
```

``` ~alice 
$ rad sync -f
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=bob]
$ git ls-remote rad
[oid=:base]	HEAD
[=base]	refs/heads/master
[=release][=release_tail]	refs/heads/releases/2
[=base]	refs/tags/qa/v2.1
[oid=:hotfix]	refs/tags/v1.0-hotfix
[oid=:release_tag]	refs/tags/v2.0
```
