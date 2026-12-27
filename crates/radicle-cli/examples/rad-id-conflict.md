First let's add Bob as a delegate, and sync the changes to Bob:

``` ~alice
$ rad id update --title "Add Bob" --description "Add Bob as a delegate" --delegate did:key:[=bob] --threshold 2 -q
[oid=:add_bob]
```
``` ~bob
$ cd heartwood
$ rad sync --fetch rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
Fetching ["rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

One thing that can happen is that two delegates propose a revision at the same
time:

``` ~alice
$ rad id update --title "Edit project name" --description "" --payload "xyz.radicle.project" "name" '"heart"' -q
[oid=:alice_edit]
```
``` ~bob
$ rad id update --title "Edit project name" --description "" --payload "xyz.radicle.project" "name" '"wood"' -q
[oid=:bob_edit]
```

When Alice syncs with Bob, she notices the problem: there are two active
revisions, and because she's created one of them she has implicitly voted
for it.

``` ~alice
$ rad sync --fetch [=repo]
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=bob]
$ rad id list
╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title               Author                                                      Status     Created   Parent  │
├────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=bob_edit:7]   Edit project name   bob      [=bob                                          ]   active     now       [=add_bob:7] │
│ ●   [=alice_edit:7]   Edit project name   alice    (you)                                              active     now       [=add_bob:7] │
│ ●   [=add_bob:7]   Add Bob             alice    (you)                                              accepted   now       [base16{7}=:identity] │
│ ●   [=identity]   Initial revision    alice    (you)                                              accepted   now       none    │
╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

Hints:
  ● active
  ● accepted
  ● rejected:
    ✘ … by delegate votes   ↥ … by parent   ⇄ … by sibling
$ rad id show [=alice_edit:7]
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Edit project name                                             │
│ Revision [=alice_edit                           ]                      │
│ Parent   [=add_bob                              ]                      │
│ Blob     [oid=:blob                             ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    active                                                        │
│ Quorum   no                                                            │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ? did:key:[=bob                                          ] bob         │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,14 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
-      "name": "heartwood"
+      "name": "heart"
     }
   },
   "delegates": [
     "did:key:[=alice]",
     "did:key:[=bob]"
   ],
   "threshold": 2
 }
```

If she tries to accept Bob's revision she'll receive an appropriate error:

``` ~alice (fail)
$ rad id accept [=bob_edit:7]
✗ Error: apply failed: delegate already accepted a sibling revision '[=alice_edit]'
```

Alice decides to go with Bob's proposal. She requests redaction of her own
revision, but her vote still counts while it can be accepted.

``` ~alice
$ rad id redact [=alice_edit:7] -q
```
``` ~alice (fail)
$ rad id accept [=bob_edit:7]
✗ Error: apply failed: delegate already accepted a sibling revision '[=alice_edit]'
```

Bob rejects Alice's proposal. With two delegates, this rules out acceptance
and completes the redaction. Alice can now accept Bob's proposal.

``` ~bob
$ rad sync --fetch [=repo]
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
$ rad id reject [=alice_edit:7] -q
```
``` ~alice
$ rad sync --fetch [=repo]
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=bob]
$ rad id accept [=bob_edit:7] -q
$ rad id list
╭────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title               Author                                                      Status     Created   Parent  │
├────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=bob_edit:7]   Edit project name   bob      [=bob                                          ]   accepted   now       [=add_bob:7] │
│ ●   [=add_bob:7]   Add Bob             alice    (you)                                              accepted   now       [=identity] │
│ ●   [=identity]   Initial revision    alice    (you)                                              accepted   now       none    │
╰────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

Hints:
  ● active
  ● accepted
  ● rejected:
    ✘ … by delegate votes   ↥ … by parent   ⇄ … by sibling
```

Alice's revision was redacted and is no longer visible. Bob syncs and sees
that the conflict is resolved:

``` ~bob
$ rad sync --fetch [=repo]
Fetching [=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```
``` ~bob (fail)
$ rad id show [=alice_edit:7]
✗ Error: revision `[=alice_edit]` not found
```
