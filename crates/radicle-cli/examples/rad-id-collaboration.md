It's common that in projects where there are already multiple
delegates that one of those delegates meets someone that they want to
bring into the project. So let's see how Alice and Bob end up inviting
Eve to the project.

First, we'll start off with Alice adding Bob. It's necessary for Bob
to have a fork of the project and Alice must be aware of the fork.
Both seeds accept Bob's fork, so he can announce it to both
of them. We use `-o no-sync` to set the replication target explicitly
in the following `rad sync` command:

``` ~bob
$ rad clone rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --scope followed
✓ Seeding policy updated for ["rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo] with scope 'followed'
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 1 seed(s)
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for [=alice]
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ Radicle Heartwood Protocol & Stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
$ cd ./heartwood
$ git push -o no-sync rad master
$ rad sync --announce --replicas 2
✓ Synced with 2 seed(s)
```

If Alice wants to ensure that both her and Bob need to agree on merges
to the default branch, she must set the `threshold` to `2` when adding
Bob as a delegate:

``` ~alice (fail)
$ rad id update --repo [=repo] --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob] --no-confirm -q
✗ Error: failed to verify delegates for [=repo]
✗ Error: the threshold of 2 delegates cannot be met..
✗ Error: the delegate did:key:[=bob] is missing
✗ Hint: run `rad follow did:key:[=bob]` to follow this missing peer
✗ Error: fatal: refusing to update identity document
```

We can see that `the threshold of 2 delegates cannot be met` when Alice
attempts to do this. This is because she requires Bob's default branch
to ensure that the threshold can be met and the canonical version of
the default branch (`refs/heads/<default branch>` at the top-level of
the storage) can be updated.

So, instead Alice needs to first follow Bob and fetch his references:

``` ~alice
$ rad follow did:key:[=bob] --alias bob
✓ Follow policy updated for [=bob] (bob)
$ rad sync --fetch
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
$ rad id update --repo [=repo] --title "Add Bob" --description "" --threshold 2 --delegate did:key:[=bob] --no-confirm -q
[oid=:add_bob]
$ rad sync
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
✓ Synced with 3 seed(s)
```

Bob can confirm that he was made a delegate by fetching the update:

``` ~bob
$ rad sync --fetch
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
$ rad inspect --delegates
did:key:[=alice] (alice)
did:key:[=bob] (bob)
```

Later, Bob meets Eve at a conference and she wants to take part in the
project. For Bob to propose Eve, similar steps need to happen as
between Alice and Bob. Eve first needs to set up a fork. Only one
seed accepts her fork at this point. The other seed, `distrustful`,
only follows Alice and Bob.

``` ~eve
$ rad clone [=repo] --scope followed
✓ Seeding policy updated for [=repo] with scope 'followed'
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 1 seed(s)
✓ Creating checkout in ./heartwood..
✓ Remote alice@[=alice] added
✓ Remote-tracking branch alice@[=alice]/master created for [=alice]
✓ Remote bob@[=bob] added
✓ Remote-tracking branch bob@[=bob]/master created for [=bob]
✓ Repository successfully cloned under [..]/heartwood/
╭────────────────────────────────────╮
│ heartwood                          │
│ Radicle Heartwood Protocol & Stack │
│ 0 issues · 0 patches               │
╰────────────────────────────────────╯
Run `cd heartwood` to go to the repository directory.
$ cd ./heartwood
$ git push -o no-sync rad master
$ rad sync --announce --replicas 1
✓ Synced with 1 seed(s)
```

Bob then adds Eve as a delegate:

``` ~bob
$ rad id update --repo [=repo] --title "Add Eve" --description "" --delegate did:key:[=eve] --no-confirm -q
[oid=:add_eve]
$ rad sync
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
✓ Synced with 3 seed(s)
```

Notice how there was no need to follow Eve right away in this case?
This is because Bob can meet the threshold of 2 without Eve, he
has Alice and his default reference.

Since there are two delegates when Bob adds Eve, Alice needs to accept
the change to meet a quorum of votes (`votes >= (delegates / 2) + 1`):

``` ~alice
$ rad sync --fetch
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
$ rad id list
╭───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╮
│ ●   ID        Title              Author                                                      Status     Created   Parent  │
├───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────┤
│ ●   [=add_eve:7]   Add Eve            bob      [=bob                                          ]   active     now       [=add_bob:7] │
│ ●   [=add_bob:7]   Add Bob            alice    (you)                                              accepted   now       [base16{7}=:identity] │
│ ●   [=identity]   Initial revision   alice    (you)                                              accepted   now       none    │
╰───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────╯

Hints:
  ● active
  ● accepted
  ● rejected:
    ✘ … by delegate votes   ↥ … by parent   ⇄ … by sibling
$ rad inspect [=repo] --sigrefs
[=alice] [oid=:alice_refs] parent
[=bob] [oid=:bob_refs] parent
$ rad id accept [=add_eve:7]
✓ Revision [=add_eve] accepted
╭────────────────────────────────────────────────────────────────────────╮
│ Title    Add Eve                                                       │
│ Revision [=add_eve                              ]                      │
│ Parent   [=add_bob                              ]                      │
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
$ rad sync --replicas 4
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
✓ Synced with 4 seed(s)
$ rad inspect [=repo] --sigrefs
[=alice] [oid=:updated_refs] parent
[=bob] [=bob_refs] parent
[=eve] [oid=:eve_refs] parent
```

Eve runs `rad sync`. Her fork may already have reached the other
nodes through announcements. Either way, we can check that both
seeds now have Eve's latest signed refs:

``` ~eve
$ rad sync
Fetching [=repo] from the network, found 2 potential seed(s).
✓ Target met: 2 seed(s)
🌱 Fetched from [=distrustful]
🌱 Fetched from [=seed]
✓ Nothing to announce, already in sync with 4 seed(s) (see `rad sync status`)
$ rad sync status --sort-by alias
╭─────────────────────────────────────────────────────────╮
│ Node ID           Alias         ?   SigRefs   Timestamp │
├─────────────────────────────────────────────────────────┤
│ (you)             eve           ✓   [=eve_refs:7]   now       │
│ z6MknSL…StBU8Vi   alice         ✓   [=eve_refs:7]   now       │
│ z6Mkt67…v4N1tRk   bob           ✓   [=eve_refs:7]   now       │
│ z6MkvVv…Z1Ct4tD   distrustful   ✓   [=eve_refs:7]   now       │
│ z6MkuPZ…xEuaPUp   seed          ✓   [=eve_refs:7]   now       │
╰─────────────────────────────────────────────────────────╯
```
