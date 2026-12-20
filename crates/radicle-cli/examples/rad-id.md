At some point in the lifetime of a Radicle project you may want to
collaborate with someone else allowing them to become a project
maintainer. This requires adding them as a `delegate` and possibly
editing the `threshold` for passing new changes to the identity of the
project.

For cases where `threshold > 1`, it is necessary to gather a quorum of
signatures to update the Radicle identity. To do this, we use the `rad id`
command. For now, since we are the only delegate, and `threshold` is `1`, we
can update the identity ourselves.

Let's add Bob as a delegate using his DID and update the threshold to `2`.

```
$ rad id update --title "Add Bob" --description "Add Bob as a delegate" --delegate did:key:[=bob] --threshold 2
✓ Identity revision [oid=:add_bob] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Bob                                                       │
│ Revision [=add_bob                              ]                      │
│ Parent   [oid=:identity                         ]                      │
│ Blob     [oid=:blob                             ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
│                                                                        │
│ Add Bob as a delegate                                                  │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,13 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
-    "did:key:[=alice]"
+    "did:key:[=alice]",
+    "did:key:[=bob]"
   ],
-  "threshold": 1
+  "threshold": 2
 }
```

The diff shows Bob joining Alice in the list of delegates and the threshold
increasing from one to two. Alice's signature is enough to reach quorum
under the previous threshold.

We can verify that the change took effect by listing the current identity
document:

```
$ rad inspect --identity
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
    "did:key:[=bob]"
  ],
  "threshold": 2
}
```

We can also look at the document's COB directly:
```
$ rad inspect
[rid=:repo]
$ rad cob log --object [=identity] --type xyz.radicle.id --repo [=repo]
commit   [=add_bob]
parent   [=identity]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "revision",
      "title": "Add Bob",
      "description": "Add Bob as a delegate",
      "blob": "[=blob]",
      "parent": "[=identity]",
      "signature": "z[base58btc{87,88}=:signature]"
    }

commit   [=identity]
author   [=alice]
date     Thu, 15 Dec 2022 17:28:04 +0000

    {
      "type": "revision",
      "title": "Initial revision",
      "blob": "[oid=:original_blob]",
      "parent": null,
      "signature": "z[base58btc{87,88}=:initial_signature]"
    }

```

We can use `rad id show` to show the changes of an accepted update:

```
$ rad id show [=add_bob]
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Bob                                                       │
│ Revision [=add_bob                              ]                      │
│ Parent   [=identity                             ]                      │
│ Blob     [=blob                                 ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
│                                                                        │
│ Add Bob as a delegate                                                  │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,13 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
-    "did:key:[=alice]"
+    "did:key:[=alice]",
+    "did:key:[=bob]"
   ],
-  "threshold": 1
+  "threshold": 2
 }
```

Note that once a revision is accepted, it can't be edited, redacted or otherwise
acted upon:

``` (fail)
$ rad id redact [=add_bob]
✗ Error: [..]
```
``` (fail)
$ rad id reject [=add_bob]
✗ Error: [..]
```
``` (fail)
$ rad id accept [=add_bob]
✗ Error: [..]
```

If no updates are specified then we are told that our command had no effect:

```
$ rad id update --title "Update canonical branch" --description "Update the canonical branch to `main`"
Nothing to do. The document is up to date. See `rad inspect --identity`.
```
