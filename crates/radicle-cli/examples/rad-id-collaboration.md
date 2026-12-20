It's common that in projects where there are already multiple
delegates that one of those delegates meets someone that they want to
bring into the project. So let's see how Alice and Bob end up inviting
Eve to the project.

First, we'll start off with Alice adding Bob. It's necessary for Bob
to have a fork of the project and Alice must be aware of the fork:

``` ~bob
$ rad clone rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --scope followed
✓ Seeding policy updated for ["rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] with scope 'followed'
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for z6MknSL…StBU8Vi
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ Radicle Heartwood Protocol & Stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
$ cd ./heartwood
$ git push rad master
```

If Alice wants to ensure that both her and Bob need to agree on merges
to the default branch, she must set the `threshold` to `2` when adding
Bob as a delegate:

``` ~alice (fails)
$ rad id update --repo [=repo] --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob] --no-confirm -q
✗ Error: failed to verify delegates for [=repo]
✗ Error: a threshold of 2 delegates cannot be met, found 1 delegate(s) and the following delegates are missing [did:key:[=bob]]
✗ Hint: run `rad follow did:key:[=bob]` to follow this missing peer
✗ Hint: run `rad sync -f` to attempt to fetch the newly followed peers
✗ Error: fatal: refusing to update identity document
```

We can see that `a threshold of 2 delegates cannot be met` when Alice
attempts to do this. This is because she requires Bob's default branch
to ensure that the threshold can be met and the canonical version of
the default branch (`refs/heads/<default branch>` at the top-level of
the storage) can be updated.

So, instead Alice needs to first follow Bob and fetch his references:

``` ~alice
$ rad follow did:key:[=bob] --alias bob
✓ Follow policy updated for [=bob] (bob)
$ rad sync
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 1 node(s)
$ rad id update --repo [=repo] --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob] --no-confirm -q
[oid=:add_bob]
$ rad sync
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 3 node(s)
```

Bob can confirm that he was made a delegate by fetching the update:

``` ~bob
$ rad sync
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 1 node(s)
$ rad inspect --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
```

Later, Bob meets Eve at a conference and she wants to take part in the
project. For Bob to propose Eve, similar steps need to happen as
between Alice and Bob. Eve first needs to set up a fork:

``` ~eve
$ rad clone [=repo] --scope followed
✓ Seeding policy updated for [=repo] with scope 'followed'
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for z6MknSL…StBU8Vi
✓ Remote bob@[=bob] added
✓ Remote-tracking branch bob@[=bob]/master created for z6Mkt67…v4N1tRk
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ Radicle Heartwood Protocol & Stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
$ cd ./heartwood
$ git push rad master
```

Bob then adds Eve as a delegate:

``` ~bob
$ rad id update --repo [=repo] --title "Add Eve" --description "" --delegate did:key:[=eve] --no-confirm -q
[oid=:add_eve]
$ rad sync
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 3 node(s)
```

Notice how there was no need to follow Eve right away in this case?
This is because Bob can meet the threshold of 2 without Eve, he
has Alice and his default reference.

Since there are two delegates when Bob adds Eve, Alice needs to accept
the change to meet a quorum of votes (`votes >= (delegates / 2) + 1`):

``` ~alice
$ rad sync
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetched repository from 2 seed(s)
✓ Nothing to announce, already in sync with 3 node(s) (see `rad sync status`)
$ rad id list
╭────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title              Author                     Status     Created │
├────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=add_eve:7]   Add Eve            bob      z6Mkt67…v4N1tRk   active     now     │
│ ●   [=add_bob:7]   Add Bob            alice    (you)             accepted   now     │
│ ●   [base16{7}=:identity]   Initial revision   alice    (you)             accepted   now     │
╰────────────────────────────────────────────────────────────────────────────────╯
$ rad inspect [=repo] --sigrefs
[=alice] [oid=:alice_refs]
[=bob] [oid=:bob_refs]
$ rad id accept [=add_eve:7]
✓ Revision [=add_eve] accepted
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Eve                                                       │
│ Revision [=add_eve                              ]                      │
│ Blob     [oid=:delegates                        ]                      │
│ Author   did:key:[=bob                                          ]      │
│ State    accepted                                                      │
│ Quorum   yes                                                           │
├────────────────────────────────────────────────────────────────────────┤
│ ✓ did:key:[=alice                                        ] alice (you) │
│ ✓ did:key:[=bob                                          ] bob         │
╰────────────────────────────────────────────────────────────────────────╯
```

At this point, when Alice runs `rad sync`, she will fetch Eve's fork
since she has become a delegate:

``` ~alice
$ rad sync --timeout 3s
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 3 node(s)
$ rad inspect [=repo] --sigrefs
[=alice] [oid=:updated_refs] parent
[=bob] [=bob_refs] parent
[=eve] [oid=:eve_refs] parent
```

Since the network is eventually consistent, if Eve decides to `sync`
(this could also happen through a transient announcement), then we can
see that both seeds are `synced`:

``` ~eve
$ rad sync
✓ Fetching [=repo] from z6MkvVv…Z1Ct4tD@[..]..
✓ Fetching [=repo] from z6MkuPZ…xEuaPUp@[..]..
✓ Fetched repository from 2 seed(s)
✓ Synced with 3 node(s)
$ rad sync status
╭─────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   Node                            Address                        Status   Tip       Timestamp │
├─────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   eve           (you)                                                     [=eve_refs:7]   now       │
│ ●   bob           z6Mkt67…v4N1tRk                                  synced   [=eve_refs:7]   now       │
│ ●   distrustful   z6MkvVv…Z1Ct4tD   distrustful.radicle.xyz:8776   synced   [=eve_refs:7]   now       │
│ ●   seed          z6MkuPZ…xEuaPUp   seed.radicle.xyz:8776          synced   [=eve_refs:7]   now       │
╰─────────────────────────────────────────────────────────────────────────────────────────────────╯
```
