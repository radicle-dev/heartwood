To display a repository's identifier, or *RID*, you may use the `rad inspect`
command from inside a working copy:

```
$ rad inspect
[rid ≕ repo]
```

As a shorthand, you can also simply use `rad .`:

```
$ rad .
[=repo]
```

It's also possible to display all of the repository's git references:

```
$ rad inspect --refs
[=alice]
└── refs
    ├── cobs
    │   └── xyz.radicle.id
    │       └── [oid ≕ identity]
    ├── heads
    │   └── master
    └── rad
        ├── id
        ├── root
        └── sigrefs
```

And sigrefs:

```
$ rad inspect --sigrefs
[=alice] [oid ≕ sigrefs] root
```

Or display the repository identity's payload and delegates:

```
$ rad inspect --payload
{
  "xyz.radicle.project": {
    "defaultBranch": "master",
    "description": "Radicle Heartwood Protocol & Stack",
    "name": "heartwood"
  }
}
$ rad inspect --delegates
did:key:[=alice] (alice)
```

Finally, the `--history` flag allows you to examine the identity document's
history:

```
$ rad inspect --history
commit [=identity]
blob   [oid=:original_blob]
date   Thu, 15 Dec 2022 17:28:04 +0000

    Initialize identity

 {
   "payload": {
     "xyz.radicle.project": {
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

The identity document is the metadata associated with a repository, that is
only changeable by delegates.
