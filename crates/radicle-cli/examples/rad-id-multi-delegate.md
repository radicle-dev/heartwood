``` ~alice
$ rad id -q --no-confirm --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji update --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob]
[oid=:add_bob]
$ rad inspect --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --sigrefs
[=alice] [..] parent
[=bob] [..] parent
[=eve] [oid=:eve_refs] parent
```

``` ~bob
$ rad watch --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --node [=eve] -r 'refs/rad/sigrefs' -t [=eve_refs] -i 500 --timeout 5000ms
$ rad sync --fetch --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
Fetching ["rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
$ rad id --repo [=repo]
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title              Author                                                      Status     Created   Parent  │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=add_bob:7]   Add Bob            alice    [=alice                                        ]   accepted   now       [base16{7}=:identity] │
│ ●   [=identity]   Initial revision   alice    [=alice                                        ]   accepted   now       none    │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

Hints:
  ● active
  ● accepted
  ● rejected:
    ✘ … by delegate votes   ↥ … by parent   ⇄ … by sibling
$ rad inspect --repo [=repo] --sigrefs
[=alice] [..] parent
[=bob] [..] root
[=eve] [..] parent
$ rad inspect --repo [=repo] --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
$ rad id --no-confirm --repo [=repo] update --title "Add Eve" --description "" --delegate did:key:[=eve]
✓ Identity revision [oid=:add_eve] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Eve                                                       │
│ Revision [=add_eve                              ]                      │
│ Parent   [=add_bob                              ]                      │
│ Blob     [oid=:delegates                        ]                      │
│ Author   did:key:[=bob                                          ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=bob                                          ] bob   (you) │
│ ? did:key:[=alice                                        ] alice       │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,14 +1,15 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]",
-    "did:key:[=bob]"
+    "did:key:[=bob]",
+    "did:key:[=eve]"
   ],
   "threshold": 2
 }
```

``` ~alice
$ rad sync --fetch --repo [=repo]
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=eve]
🌱 Fetched from [=bob]
$ rad inspect --repo [=repo] --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
$ rad id --no-confirm --repo [=repo] accept [=add_eve]
✓ Revision [=add_eve] accepted
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Eve                                                       │
│ Revision [=add_eve                              ]                      │
│ Parent   [=add_bob                              ]                      │
│ Blob     [=delegates                            ]                      │
│ Author   did:key:[=bob                                          ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ✓ did:key:[=bob                                          ] bob         │
╰────────────────────────────────────────────────────────────────────────╯
$ rad inspect --repo [=repo] --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
did:key:[=eve] (eve)
```

``` ~alice
$ rad id -q --no-confirm --repo [=repo] update --title "Make private" --description "" --visibility private
[oid=:private]
```

We can list all revisions:

``` ~alice
$ rad id list
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title              Author                                                      Status     Created   Parent  │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=private:7]   Make private       alice    (you)                                              active     now       [=add_eve:7] │
│ ●   [=add_eve:7]   Add Eve            bob      [=bob                                          ]   accepted   now       [=add_bob:7] │
│ ●   [=add_bob:7]   Add Bob            alice    (you)                                              accepted   now       [=identity] │
│ ●   [=identity]   Initial revision   alice    (you)                                              accepted   now       none    │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

Hints:
  ● active
  ● accepted
  ● rejected:
    ✘ … by delegate votes   ↥ … by parent   ⇄ … by sibling
```

Despite being a delegate, Bob can't edit or redact Alice's revision:

``` ~bob (fail)
$ rad id redact [=private]
[..]
```
``` ~bob (fail)
$ rad id edit --title "Boo!" --description "Boo!" [=private]
[..]
```

Alice can edit:

``` ~alice
$ rad id edit --title "Make private" --description "Privacy is cool." [=private]
✓ Revision [=private] edited
$ rad id show [=private]
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Make private                                                  │
│ Revision [=private                              ]                      │
│ Parent   [=add_eve                              ]                      │
│ Blob     [oid=:private_blob                     ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
│                                                                        │
│ Privacy is cool.                                                       │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ? did:key:[=bob                                          ] bob         │
│ ? did:key:[=eve                                          ] eve         │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,15 +1,18 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]",
     "did:key:[=bob]",
     "did:key:[=eve]"
   ],
-  "threshold": 2
+  "threshold": 2,
+  "visibility": {
+    "type": "private"
+  }
 }
```

And she can redact her revision:

``` ~alice
$ rad id redact [=private]
✓ Revision [=private] redacted
```
``` ~alice (fail)
$ rad id show [=private]
✗ Error: revision `[=private]` not found
```

Finally, Alice can also propose to remove Bob:
``` ~alice
$ rad id --no-confirm --repo [=repo] update --title "Remove Bob" --description "" --rescind did:key:[=bob]
✓ Identity revision [oid=:remove] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Remove Bob                                                    │
│ Revision [=remove                               ]                      │
│ Parent   [=add_eve                              ]                      │
│ Blob     [oid=:updated_blob                     ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ? did:key:[=bob                                          ] bob         │
│ ? did:key:[=eve                                          ] eve         │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,15 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]",
-    "did:key:[=bob]",
     "did:key:[=eve]"
   ],
   "threshold": 2
 }
```
