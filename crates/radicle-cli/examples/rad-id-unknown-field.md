The payloads in the identity document are extensible and arbitrary fields can be
added. Here we will add an emoji alias for the heartwood project:

```
$ rad id update --title "Add emoji alias" --description "Adding alias field" --payload xyz.radicle.project alias '"❤️🪵"'
✓ Identity revision [oid=:alias] created
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add emoji alias                                               │
│ Revision [=alias                                ]                      │
│ Parent   [oid=:identity                         ]                      │
│ Blob     [oid=:blob                             ]                      │
│ Author   did:key:[=alice                                        ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
│                                                                        │
│ Adding alias field                                                     │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
╰────────────────────────────────────────────────────────────────────────╯

@@ -1,13 +1,14 @@
 {
   "payload": {
     "xyz.radicle.project": {
+      "alias": "❤️🪵",
       "defaultBranch": "master",
       "description": "Radicle Heartwood Protocol & Stack",
       "name": "heartwood"
     }
   },
   "delegates": [
     "did:key:[=alice]"
   ],
   "threshold": 1
 }
```

We can see that the project payload still loads by using `rad ls` which will
attempt to deserialize the payload:

```
$ rad ls
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ Name        RID                                 Visibility   Head      Description                        │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ heartwood   [rid=:repo]   public       [base16{7}=:base]   Radicle Heartwood Protocol & Stack │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────╯
```
