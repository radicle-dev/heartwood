Let's add a payload field and then delete it.

```
$ rad id update --title "Add field" --description "Add a new 'web' field" --payload xyz.radicle.project web '"https://acme.example"'
✓ Identity revision [oid=:add_web] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add field                                                     │
│ Revision [=add_web                              ]                      │
│ Parent   [oid=:identity                         ]                      │
│ Blob     [oid=:updated_blob                     ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
│                                                                        │
│ Add a new 'web' field                                                  │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,13 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
-      "name": "heartwood"
+      "name": "heartwood",
+      "web": "https://acme.example"
     }
   },
   "delegates": [
     "did:key:[=alice]"
   ],
   "threshold": 1
 }
```

Now let's delete it by setting it to `null`.

```
$ rad id update --title "Delete field" --description "Delete 'web'" --payload xyz.radicle.project web null
✓ Identity revision [oid=:delete_web] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Delete field                                                  │
│ Revision [=delete_web                           ]                      │
│ Parent   [=add_web                              ]                      │
│ Blob     [oid=:original_blob                    ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
│                                                                        │
│ Delete 'web'                                                           │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,14 +1,13 @@
 {
   "payload": {
     "xyz.radicle.project": {
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
-      "name": "heartwood",
-      "web": "https://acme.example"
+      "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]"
   ],
   "threshold": 1
 }
```

Note that we cannot delete mandatory fields:

``` (fails)
$ rad id update --title "Delete default branch" --payload xyz.radicle.project defaultBranch null
✗ Error: failed to verify `xyz.radicle.project`, missing field `defaultBranch`
```
