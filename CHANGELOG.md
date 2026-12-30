# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 1.12.0 - 2026-12-30

### Upgrading

- On startup, the node creates the collaborative object (COB) cache if
  it is missing, but no longer migrates an existing cache automatically.
  If `rad node start` or `radicle-node` reports that the database is out
  of date, run `rad cob migrate` and start the node again.
  A cache already up to date for 1.11.0 needs no migration for 1.12.0.

### Improvements

- `node.reserved` reserves one inbound connection for each listed node ID
  within `node.limits.connection.inbound`.
  The node refuses to start if you attempt to reserve more connections than
  the inbound connection limit would allow.
- Nodes now limit pending inbound handshakes separately from established
  connections. Both limits use `node.limits.connection.inbound`.
- Idle connections use less bandwidth. Nodes now send at most 255 bytes
  of padding per ping and request at most 255 bytes per pong.
- Nodes use less CPU when processing node announcements with a zero
  nonce. They assign a proof-of-work score of zero without running scrypt.
- Loading COB histories is faster and uses less memory, especially for
  long histories without branches. The node reuses verified changes when
  reading a history and checks the tree signature first for older changes
  with a single signature.
- Fetches and cache rebuilds reuse identity lookups across issues and
  patches in the same repository.
- COB log messages now identify the repository and object by URI.
  Warnings about unreachable changes also identify the author whose
  published history is missing the change.
- `rad issue list` and `rad patch list` now show a yellow exclamation
  mark in place of the status symbol when an issue or patch may be
  incomplete because some changes are unreachable from their authors'
  namespaces. Use `rad [patch|issue] show` to investigate.

### Fixes

- A failed `COMMIT` no longer leaves the database connection inside a
  transaction. Previously, a node with a `journalMode` other than the
  default `WAL` could stop updating its routing table and address book
  until it was restarted.
- Older clones may lack the namespaces needed to verify the repository
  identity under the rules introduced in 1.11.0. For repositories you
  seed, the node now tries to fetch the missing history from known seeds
  in the background. It makes up to three attempts per repository after
  each startup. On success, it rebuilds the issue and patch cache for
  that repository and announces it again if it is public.
- Rolling back a cache rebuild no longer discards issue and patch updates
  from a concurrent fetch.
- A second vote by the same delegate on an identity revision no longer
  overwrites the first vote.
- The node no longer expires timers up to a millisecond early.
- A patch merged into the default branch now stays merged after a
  rename if the merge author's new default branch contains the merge
  commit, even if the old branch was deleted or rewound. If the patch
  is still listed as open, run `rad patch cache` in the repository to
  refresh the list.

## 1.11.0 - 2026-12-23

### Improvements

- `rad patch edit` accepts `--target` to change the branch a patch is
  meant to be merged into. Previously a wrong target could only be
  corrected with a raw `rad cob update` action.
- Opening a patch with `git push -o patch.target=<branch>` now warns when
  the target branch cannot be resolved locally or by quorum.
  The push still succeeds.
- If you seed only the namespaces of users you follow, `rad issue show`
  and `rad patch show` suggest whom to follow to recover missing changes.
- Fetches now discover former delegates whose votes may be needed to
  verify the repository identity. `rad clean` keeps references needed to
  verify the repository identity, issues and patches.
- Fetches reject non-fast-forward updates to collaborative object (COB)
  references and keep references needed to verify other changes.
- You can no longer delete an issue or patch if doing so would invalidate
  other users' changes, or update it if doing so would discard your own
  published changes.
- Listing issues and patches from storage is faster. If a cache rebuild
  fails or is interrupted, the previous list remains available.
- Repository initialization, fetches and pushes now update canonical
  references atomically.
- Nodes use less CPU when replaying gossip. They replay announcements in
  small batches, keep track of missed announcements per peer and use
  database indexes for routing and gossip.
- The default routing table limits increase from 1_000 to 1_000_000
  entries (`routingMaxSize`) and from 7 to 30 days (`routingMaxAge`).
- If a project name starts with `.`, `rad clone` uses the repository ID as
  the directory name unless you specify a destination.

### Fixes

- `rad patch show` no longer fails with `reference '<branch>' not found`
  when the patch targets a branch that is not a canonical reference of the
  repository. The commit count is reported as unknown and the rest of the
  patch is shown.
- Dynamic nodes skip IPv4 and IPv6 destinations for which the local
  network has no route. Routing failures no longer penalize peers, and
  nodes try alternative DNS addresses when a route is unavailable.
- A patch now merges on the quorum of the canonical reference rule that
  matches its target branch, not on the identity document threshold.
  Only merges by DIDs in the rule's `allow` set count, and they must
  reach the rule's `threshold`. A patch that targets a branch which no
  rule matches cannot merge.
- A node now relays newer versions of an announcement to peers that relayed
  an older version of it. Before, a peer could stop receiving a node's
  announcements after its direct link to that node dropped.
- A node no longer relays an inventory announcement back to peers that
  already sent it the same version, which reduces duplicate gossip traffic.
- `rad <name>` now exits with the exit code of the external command
  `rad-<name>` instead of always 1, and no longer prints a generic error
  when it fails.
- Repositories whose founder never published `rad/root` can be cloned again.
  This fixes a regression in 1.10.2.
- The Git remote helper no longer reports `HEAD` for user namespaces. This
  reverts a change made in 1.10.3.
- An invalid optional payload in an old identity revision no longer prevents
  loading a repository. For example, delegates can repair an invalid project
  name with `rad id update`.
- `rad/id` now follows the current identity revision even when accepting one
  revision also adopts a pending child revision.
- Nodes no longer disconnect a peer after two minutes while it is still
  sending a large Git pack.
- Nodes no longer use a full CPU core after a peer resets a connection.
  They no longer crash on simultaneous connections or a very large
  `gossipMaxAge`.
- When a node connects to a peer, it now checks for updates it first
  heard about through a relay but could not fetch at the time.
- Nodes now enforce `routingMaxSize` even when all routing entries are
  younger than `routingMaxAge`.
- The node's rate limiter now accounts for partial refill intervals and
  avoids overflow at high rates.
- Nodes built without SHA-256 support ignore announcements for SHA-256
  repositories without disconnecting from the peer.
- `git push` and `rad sync --announce` now count all seeds when deciding
  whether a repository is already in sync. Both ends of a replication
  range are capped at the number of available seeds.
- `rad sync` reports fetch counts correctly and excludes the local node
  when choosing seeds for private repositories.
- `rad cob create` can create issues and patches from JSON. They appear in
  `rad issue list` and `rad patch list` immediately.
- Removing the last reaction from a patch revision no longer leaves an
  empty entry behind.
- `rad inbox show` no longer crashes on deleted issues and patches.
  `rad id` handles signing failures and `rad` works in terminals that
  report a size of zero.
- If the editor exits with an error, `rad` discards the edited text.
- Diffs show the destination of copied files and the correct similarity
  scores and line counts for renamed and copied files.
- `rad inspect` works in Jujutsu repositories with secondary workspaces.
- The explorer URL printed after pushing an annotated tag now points to
  the tagged commit.
- On Windows, `rad` no longer hangs after a fetch and SSH signatures use
  the same line endings as on Unix.

### Security

- **Private repositories remain at risk.** Traffic between nodes is still
  unencrypted and peers can impersonate other nodes. `rad init` now warns
  about this when creating a private repository. We recommend that you stop
  seeding private repositories until a fix is available. See the
  [security disclosure][disclosure] for details and instructions.
- **Replayed changes.** Anyone could replay a signed change in its author's
  name on the same or another COB, for example to close an issue again
  after it had been reopened. New changes carry a second signature over
  the Git commit, which binds each change to its place in the history.
  Versions before 1.11.0 signed only the Git tree. These older changes
  count only if they appear in the history their author published for
  that object.
- **Forged delegate privileges.** Anyone could act as a delegate on issues
  and patches by citing a forged identity document. Only accepted revisions
  of the repository identity now confer privileges. If a change cites an
  unaccepted revision, its nearest accepted ancestor determines the
  author's privileges.
- **Changes applied to two objects.** Anyone could cause a delegate's next
  change to one issue or patch to apply to another as well. Only changes
  already applied to the same object can serve as parents of a new change.
- **Identity rollback.** Cloning or fetching could restore the privileges
  of a removed delegate by falling back to an older repository identity.
  Clones now fail if the advertised revision cannot be verified as part of
  the accepted history. Fetches preserve the locally verified identity if
  a peer offers an older or conflicting revision.
- **Mismatched identity documents.** An identity revision is now rejected
  if it contains a different document from the one the delegates signed.
- **Denial of service.** A peer could crash a node with an oversized message,
  invalid timestamps or a very long COB history. Missing or malformed
  references could stop fetches, and a single COB reference pointing to a
  non-commit object could prevent users from listing issues or patches.
  Nodes now handle these cases without crashing or blocking unrelated
  fetches and listings.
- **Dependencies.** We updated `anyhow`, `faster-hex`, `memmap2` and `rand`
  in response to RustSec advisories.

[disclosure]: https://radicle.dev/2026/09/23/disclosure-of-vulnerability-in-network-protocol

### Upgrading

- Git 2.47 or later and OpenSSH 9.5 or later are now required.
  `rad auth` warns when creating an identity with older versions, and
  `radicle-node` refuses to start.
- On first startup after the upgrade, the node rebuilds the issue and
  patch cache from Git to apply the new verification rules. If you use
  the CLI without running the node, run `rad cob migrate`.

### Features

- `rad cob restore` recovers missing references from signed reference
  history, either for one COB across namespaces or for all COBs in one
  user's namespace. It leaves existing references intact.
- `rad patch show` reports how many files would conflict when merging the
  latest revision into its target branch.
- Identity document payloads can now specify a version and whether they
  are mandatory. Verification fails if a mandatory payload is invalid or
  unsupported.

## 1.10.3 - 2026-09-07

### Fixes

- Repositories where the founder, i.e., the delegate of the initial version of
  the identity document, is not a delegate anymore, could not be cloned. To
  remedy, the namespace of the founder is now always fetched (just like the
  namespaces of all current delegates are also always fetched).
- Serialization and deserialization of canonical symbolic references (to and
  from JSON) was erroneously implemented under ordering assumptions that
  conflicted with the canonical JSON encoding used. The affected code was
  rewritten to not require the assumption and is now more resilient.
- Matches of reference names against raw canonical reference rules were reported
  in the wrong order. They should have been reported in descending specificity,
  but were reported in lexicographic order. Matching on raw rules was removed.
  It is now only possible to match against a validated set of canonical
  reference rules.

### Improvements

- If the environment variable `SSH_AUTH_SOCK` is empty, this is not treated as
  a path to the socket to use for communication with an SSH Agent anymore.
- The configuration value `preferredSeeds` is not populated by default anymore.
- The Git remote helper will now report the symbolic reference `HEAD` even for
  user namespaces, according to the canonical references of the repository.
- Assumptions regarding the presence of the identity document payload
  `xyz.radicle.project` were greatly relaxed. This is in preparation of future
  changes to the schema of the identity document.

## 1.10.2 - 2026-08-26

### Improvements

- `rad node start` now labels the process identifier it prints
  when executing `radicle-node`.
- On Windows, when spawning child processes, the "creation flags"
  are set more carefully. This is to avoid opening of distracting
  terminal windows (potentially stealing focus) and to detach
  `radicle-node` from the CLI properly.
- When `rad auth` loads a key into SSH Agent, it now sets a comment
  to make clear that the key is used by Radicle and the file it
  was loaded from.

### Fixes

- The Git remote helper `git-remote-rad` now supports the options
  `pushcert [if-asked|false]`. This means it will not refuse operation
  anymore if called via `git push --signed=[if-asked|false]`.
- `rad patch diff` does not print a deprecation notice about `rad diff`
  being deprecated anymore. Instead, `rad patch diff` executes `git diff`
  directly (which is what `rad diff` does anyway).
- When recomputing the identity of a repository, the resolution of
  the object identifier of the identity COB was tightened to be stricter,
  to improve security.

## 1.10.1 - 2026-08-12

### Improvements

- `rad debug` now prints the contents of `/etc/os-release` to help identifying
  the operating system.
- `rad debug` now detects HardenedBSD.
- Signature verification was tightened to use [`ed25519_dalek::VerifyingKey::verify_strict`]
  (https://docs.rs/ed25519-dalek/2.2.0/ed25519_dalek/struct.VerifyingKey.html#method.verify_strict),
  refer to the documentation of the function.

### Fixes

- Nodes would leak repository identifiers of private repositories to peers for
  which the private repository should not be visible. This was fixed.
- A regression regarding generation of ephemeral keys for communication between
  nodes was fixed.

## 1.10.0 - 2026-08-05

### Repository Identity Evaluation

The limitations of evaluating repository identities were found on multiple
repositories, including the `heartwood` repository. This prompted a review of
the evaluation logic, which resulted in several improvements.

The bulk of the improvements come from two aspects in the evaluation. The first
is keeping track of the parent and children relationship of revisions. The
second is having a richer model of a revision's state.

Every revision (except the initial revision which is created during `rad init`)
explicitly refers to a parent revision. This is similar to Git commits, which
usually refer to one parent. Similarly, root commits do not refer to any parent,
and merge commits refer to multiple parents. For repository identity, merges
are not possible. This gives the first relation of interest: We say that two
revisions `A` and `B` are in relation "parent" if `A` refers to `B` explicitly
as its parent. The inverse relation is called "child". The transitive closure
of "parent" is called "ancestor" and the transitive closure of "child" is called
"descendant". Further, we say that two revisions `A` and `B` are in relation
"sibling" if they are both in relation "parent" with the same revision `C`.

With these relationships in mind, a revision can now be in one of four states:
1. *Active*: this is the initial state of any revision when it is proposed. The
   proposal is waiting for delegates to accept or reject it. Or alternatively,
   the revision can be redacted.
   A revision will remain active, even if it has a majority of accepted votes,
   if its parent is still active.
2. *Accepted*: the revision was accepted by a majority of delegates. The
   revision can no longer be rejected nor redacted.
   When a revision is accepted, its children are also evaluated, recursively, to
   see if they also have reached a majority.
3. *Rejected*: there are now three variants of rejection for a revision:
   a. The revision was directly rejected by a majority of the delegates, by them
      casting their rejection votes.
   b. The parent of the revision was rejected, and thus this revision was
      transitively rejected.
   c. A sibling of the revision was accepted, and thus this revision (and all
      other siblings) are rejected.
4. *Redacted*: there are two variants of redaction for a revision:
   a. The author explicitly redacted (withdrew) the revision.
   b. The parent of the revision was redacted, and thus this revision was
      transitively redacted.

This modeling of revisions ensures that the evaluation of the state remains
consistent, and accounts for the previous cases we had come across in the wild.

The final ingredient that was added ensures that the evaluation remains
consistent when it involves delegates accepting a revision. A delegate can only
accept a revision if they have not accepted any other active revision that is a
sibling of the revision they are voting on.
This prevents scenarios such as Alice creating and accepting two revisions `A`
and `B`, and Bob and Eve accepting each respectively. Both revisions would then
reach majority, but the evaluation would pick one arbitrarily based on the
topological sort of the COB graph. However, with the above condition in place,
this cannot happen.

We will note that we found an inconsistency where the concurrent operations
"redact" and "accept" will produce a different identity document depending on
which is ordered first. Further analysis of the ordering of pairs of actions is
required, but is left to future work.

We scanned the network for cases where these changes in evaluation also lead
to changes in the identity document. There are some cases, but this happens
rarely: Out of several thousand repositories, only around fifteen showed
differences.

In case your repository is affected, you might need to run `rad id cache`. This
re-evaluates the identity COB and updates the `refs/rad/id` reference.

### Improvements

- `rad patch list` includes a `Labels` column, showing any assigned labels to
  the patch.
- The node can now be configured with a per-stream timeout. A new configuration
  key under `node.limits.fetchTimeout` is added and the default value remains 30
  seconds. This default is suitable for TCP connections. However on the Tor and
  I2P transports, which are higher latency, a larger timeout avoids spurious
  aborts during tunnel rebuilds or congestion.

### Fixed Bugs

- Previously, a delegate could push to the default branch, for the first time,
  while attempting to merge a patch. However, the patch would not be marked as
  merged. The Git remote helper will now fallback to the canonical default
  branch, if the default branch of the delegate could not be found, and
  correctly mark the patch as merged.
- `rad patch review` presents an appropriate error to the user when the user
  does not provide an option, one of `--accept` or `--reject`, or a summary
  message.

## 1.9.1

### Improvements

- The Gitoxide dependencies were updated after vulnerabilities were found and
  reported in a number of its crates. Also, the filtering of references in
  `radicle-fetch` is expected to perform better.

### Fixed Bugs

- Parsing `AddressType` and `Address` would fail for dependents that do not
  enable the `radicle` crate features `tor` and/or `i2p`.
  These features are enabled by default in `radicle-node`. If another program
  builds without these features and attempts to resolve addresses out of the
  database that was written to by `radicle-node`, it does not recognize these
  addresses.
  Address entries of a node that do not parse are now skipped.
- When attempting to load systemd credentials, a misleading warning was logged.
  This case is now handled correctly, and does not emit a warning.
- Since Radicle 1.9.0, the `rad` CLI uses the `ssh-agent-lib` crate for
  communication with the SSH agent. We received a bug report by a user,
  regarding failure to run `rad auth` when there were SSH certificates loaded in
  their SSH agent. We quickly identified this cause and got in touch with
  [Wiktor Kwapisiewicz](https://metacode.biz/@wiktor), the maintainer of
  `ssh-agent-lib`. After a fresh release of `ssh-agent-lib` we updated our
  dependency and communication with SSH agents that have SSH certificates loaded
  now works as intended. Thanks Wiktor!

## 1.9.0

### Minimum Supported Rust Version (MSRV)

The MSRV is updated to `1.88.0` due to dependencies requiring a higher bound.
This effectively puts all published crates in `heartwood` to an MSRV of `1.88.0`.

### Domain Name Migration

Following a domain move of the project, the names of the bootstrap nodes change:
`{iris,rosa}.radicle.{xyz → network}`.
Old names in the Radicle configuration will be detected and cause warnings to
be printed.
The systemd credential IDs that node uses change: `{xyz → dev}.radicle.node.*`.
COB type names and payload IDs remain unchanged for backwards compatibility.

### New Features

- The remote helper (`git-remote-rad`) now supports the push option
  `patch.target`. This allows users to explicitly specify a target canonical
  reference when opening or updating a patch. For example, to open a patch that
  targets the branch "backport", use `git push -o patch.target=refs/heads/backport`.
  Furthermore, strict merge and revert isolation is now enforced: patches are
  only marked as merged or reverted if the commits are pushed to the target
  branch of the patch explicitly.
- Additionally a magic push reference has been introduced to shortcut the usage
  of the aforementioned push option `patch.target`. `refs/for/<branch>` can be
  used to set the `patch.target` when used as a push target e.g.
  `git push rad HEAD:refs/for/backport`. This will use the `refs/heads/backport`
  canonical reference as its `patch.target` in place of using the push option.
- Teach `rad patch show` to show the full commit range for each revision.
  Previously, it would only show the head of the range, but not the base.
  It now shows `<base>..<head>`, where the shortened OID is used when not
  using `--verbose`, and the full OID when using `--verbose`.
  These ranges make using `git range-diff` a lot easier, since you can copy
  the range from each revision you want to compare.
- Nodes will now advertise the version of Radicle they are running in the node
  announcement as part of the "user agent", which is shared among the network.
  For example, the value that will be shared by Radicle 1.9.0 will be
  `/radicle:1.9.0/`. This value is also customizable by node operators via the
  configuration value `node.userAgent`. Refer to `rad config schema` for more
  information on the possible values. Operators that choose to set a custom
  value are asked to keep the substring `/radicle:{YOUR_VERSION}/` which allows
  for better telemetry regarding version distribution on the network.
  To opt-out of sending any meaningful user agent, set `node.userAgent = null`.
- In addition to connections via SOCKS proxy and Tor for `*.onion` names, now
  connections via SOCKS proxy and I2P for `*.i2p{,.alt}` names is now supported.
  To enable making connections via I2P, configure `node.i2p`.

### Deprecations

- The commands to read and modify particular values in Radicle configuration via
  the CLI, i.e.,
    - `rad config get`
    - `rad config push`
    - `rad config remove`
    - `rad config set`
    - `rad config unset`
  were marked as obsolete. In the future, please modify Radicle configuration
  with your favorite text editor (e.g. via `rad config edit`), or specialized
  tools like `jq`.

### Fixed Bugs

- Skip node address entries that cannot be parsed from an SQLite row into a
  valid address entry. This improves the node service, when it checks available
  peers. Previously, if it found a row it could not parse, then it would fail
  the whole process. Now, it will continue, providing valid entries to connect
  to.
- Delete invalid node addresses, of the IPv6 type, from the SQLite address book.
  Entries deleted include ones that have an address of the form `[]:port`, or
  that have an invalid address within the `[]`.
- Correctly handle the canonical reference rules that have a glob star suffix,
  e.g., `refs/heads/main*`, `refs/heads/main-*`, etc.
  Previously, these would be expanded into sub-component searches. For example,
  in the previous examples, the search would be expanded to
  `refs/heads/main**/*` and `refs/heads/main-**/*`.
  Now, the rule will match by prefix, e.g. `refs/heads/main-*` will match
  `refs/heads/main-a`, `refs/heads/main-b`, `refs/heads/main-deadbeef`, etc.

## 1.8.0

### New Features

- Teach the `rad sync` and `rad clone` commands to accept the
  `--signed-refs-feature-level` option. This option configures that fetch to use
  the minimum feature level provided when fetching from other nodes. This
  overrides the value of `node.fetch.signedReferences.featureLevel.minimum`, and
  should only be used in scenarios where it is necessary to tolerate a lower
  minimum feature level for a fetch to achieve backwards compatibility.
- Fix the signed references reading process by correctly choosing the first,
  non-replayed commit. This only occurs if duplicate signatures are found and
  the process needs to find the first legitimate commit of the namespace.
- Signed references now implement feature detection. The features are marked as
  `none`, `root`, and `parent`. If the signed references are marked as `none`
  this implies that they only contain `/refs` and `/signature` with no
  `refs/rad/root` entry nor `refs/rad/sigrefs-parent`. The next feature is
  `root`, which implies `none`, but includes `refs/rad/root`. Finally, `parent`
  implies `root`, but includes `refs/rad/sigrefs-parent`.
  This means that feature levels are monotonically increasing. This allows the
  signed references processes to detect downgrades, preventing downgrade
  attacks.
  Note that this means that a node which upgrades, and subsequently downgrades
  will appear as a downgrade attacker.
- The `rad inspect --sigrefs` command will now output the feature level of the
  signed references entry for each node.
- The signed references for the local node are automatically migrated when
  `radicle-node` first starts up. The migration occurs for each repository in
  the node's inventory, where the node has a reference
  `refs/namespaces/<NID>/refs/rad/sigrefs`. The migration will only take place
  if the `rad/sigrefs` found were below the latest feature level, i.e. `parent`.
- The fetch process, between nodes, can reject `refs/namespaces` that have a
  signed references feature level that is below an expected minimum. This
  minimum can be configured in the Radicle configuration file under
  `node.fetch.signedReferences.featureLevel.minimum`.

## 1.7.1

### Fixed Bugs

- The fix to ambiguous IPv6 addresses, e.g. `::1:8776` vs. `[::1]:8776`,
  resulted in backward incompatibility. Configuration files containing addresses
  in the ambiguous format could not be parsed anymore. Partially undo this change
  to stay backward compatible, but log a warning in case ambiguous addresses are
  encountered.
- In commit `d3bc868e84c334f113806df1737f52cc57c5453d` which was released in
  version 1.7.0, the criteria for verification of Signed References was changed
  to be more strict. In particular, to require the reference `refs/rad/root`
  pointing at the root commit in the history of the repository identity.
  This was done under the assumption that the overwhelming majority of
  repositories on the network would have this reference, thus not many users
  would be negatively affected, in a trade for improved security.
  It turned out that this assumption was wrong, and that a larger-than-expected
  portion of the network is affected by verification errors. The change is
  reverted, relaxing the verification criteria again.

## 1.7.0

### Release Highlights

- The "Signed References" feature was reimplemented. The commits in
  `refs/rad/sigrefs` will now only verify if they carry an appropriate value for
  `refs/rad/root` in the associated `refs` blob. This reference was introduced
  in commit `989edacd564fa658358f5ccfd08c243c5ebd8cda`, which was released via
  version 1.1.0.
  Also, the new reference `refs/rad/sigrefs-parent` is introduced. If present,
  its target must match the parent commit. This is to prevent replay. It is
  optional to maintain backwards compatibility, and might become mandatory
  (like `refs/rad/root` does in this release) in the future.
  Further, the new implementation detects replay of `refs` blobs. In order to do
  so, it walks the history of `refs/rad/sigrefs` backwards to the root commit,
  if `refs/rad/sigrefs-parent` is not set.

### New Features

- The block policy for `NodeId`'s is used for limiting the namespaces fetched
  from other nodes. It is now also extended to block connections to the blocked
  `NodeId`.
- The set of references returned by `references_of` were restricted to `heads`,
  `tags`, `notes`, `rad`, and `cobs`. The restriction is lifted, and the only
  references filtered out are `refs/tmp/heads` – used by `radicle-remote-helper`
  to create temporary patches.
- The `rad id` command will provide a better error message when a non-delegate
  attempts to modify the identity document.
- The `journal_mode` and `synchronous` pragmas can now be configured using the
  configuration file. The default values used are `WAL` and `NORMAL`, which
  generates less I/O operations. On power loss, transactions might be rolled
  back, but SQLite still guarantees consistency in this mode.

### Fixed Bugs

- When preparing commands to execute, the `shlex` crate was used on all platforms.
  The semantics on Windows are different (e.g. '\' is a path separator on Windows
  but marks an escape sequence on Unix-like systems), which lead to issues when
  attempting to execute child processes.
  This is fixed by using `winsplit` on Windows instead.
- On Windows, zombie `git-upload-pack` processes are now prevented by using the
  "Job" API of the operating system to group child processes and their children.
- On Windows, signal handling was not supported. The `radicle-node` executable
  will now respect signal handling on Windows.
- Commands sent to the `Service` would never respond when it encountered errors.
  This would result in timeouts when commands are run from the `rad` CLI.
  The `Service` has now learned to return results when an error occurs which
  will be reported back to the user.
- Parsing addresses involving an IPv6 host failed if they were enclosed in
  square brackets, e.g. in `rad node connect z6Mk…@[::1]:8776`.
  Also, ambiguous addresses would parse, e.g. `::1:8776` would be
  indistinguishable from `[::1]:8776`. Since a port number is always required
  along a host when providing an address, IPv6 addresses now always require
  brackets to avoid confusion.
- On Windows, use `CONIN$` to reopen the terminal input stream, instead of refusing
  to launch an editor for `radicle-remote-helper`

### Deprecations

- The `rad fork` command was confusing, and mislead users as to what its purpose
  was. Many believed it to create a hard-fork of the repository. Instead, it
  pushed the default branch to the local user's namespace. The command is now
  deprecated, and the user should use `git push` instead.

### Breaking Changes

- The `Connected` state of a peer no longer contains fetching information. This
  information was returned when requesting for `Seeds` on the control socket.
  Callers should no longer expect the `fetching` inside that JSON result.
- The `rad node debug` information for ongoing fetches contained the number of
  subscribers awaiting for results, this was removed.
- The `TypeName` strings defined in `radicle-cob` are restricted to reflect the
  size limits on domain names as specified in
  [RFC-1035](https://www.rfc-editor.org/rfc/rfc1035#section-2.3.4).
- The `--timeout` flag, which is available on a number of CLI subcommands, now
  takes a human-readable duration as parameter, E.G. "9s" or "1min" instead of
  "9" or "60".

## 1.6.1

### Fixed Bugs

#### Improve Logging

The introduction of new logs in `radicle-node` caused too many log lines to be
output. All logs were evaluated and adjusted to a more suitable log level.

#### Improve `Service::fetch_missing_repositories`

If the check for `storage.contains` failed with an error, the whole process of
fetching missing repositories would fail. Instead, the error is logged and it
continues to gather repositories to fetch.

#### Surface Underlying I/O Error for `radicle-fetch`

When an I/O error would occur within the `gix-transport` crate, the underlying
error would become opaque. This makes it hard to debug the issue when it occurs.
Instead, surface the I/O error so that it can be inspected.

## 1.6.0

### Release Highlights

#### Migrating `radicle-node` to `mio`

The crates [`netservices`], [`io-reactor`], and [`popol`] were crucially valuable
for implementing `radicle-node`. However, they are not ideal dependencies for
ensuring long-term health of the network I/O layer:

- [`popol`] is only intended to support Unix-like platforms, and support on other
  platforms, like Windows, is desired.
- Even though [`io-reactor`] defines the trait [`reactor::poller::Poll`] to
  potentially support multiple I/O polling mechanisms, there is only one single
  implementation wrapping [`popol`]. Issues for other polling crates are open
  since 2023 without tangible progress: [#10 for `mio`], [#9 for `polling`],
  [#8 for `epoll`]. This suggests that it is not a high priority for the maintainers
  to integrate with other polling abstractions which might offer better
  cross-platform compatibility when compared to `popol`.
- The trait [`reactor::poller::Poll`] can only be implemented for file
  descriptors which also implement [`std::os::fd::raw::AsRawFd`], which is only
  implemented on Unix-like platforms and WASI. It is believed that this is
  leaked from `popol` as the only known implementation of the trait wraps it.
- To benefit from network effects, it would be nice to see others maintaining crates
  that depend on `io-reactor`. However, according to crates.io, the
  [only dependent is `radicle-node`] (via `netservices`). Contrary to that,
  at the time of writing, `mio` has 494 dependents according to
  [crates.io][mio reverse dependencies], and, notably, `tokio`, which has
  30628 dependents on [crates.io][tokio reverse dependencies], is dependent on
  [`mio`]. We therefore think that even if `mio` is obsoleted, e.g. by [`a10`]
  (which is based on [`io_uring`] on Linux and could potentially build on top of
  [I/O rings on Windows]) the people behind a large network of dependent projects
  are expected to come up with new ideas and solutions, that Radicle would then
  benefit from.
- One downside of using `mio` is that it forces the use of [`mio::Token`] to
  identify sources (while a type that is `Eq + Clone` might be enough). Another
  downside is that it forces the use of the types in [`mio::net`] for sockets,
  which need to be converted to/from [`std::net`] if required. These
  distinctions are also [noted by cloudhead]. This is acceptable to the team, in
  order to leverage the benefits of a well-tested and cross-platform network I/O
  layer.

[`netservices`]: https://crates.io/crates/netservices
[`io-reactor`]: https://crates.io/crates/io-reactor
[`popol`]: https://crates.io/crates/popol
[`reactor::poller::Poll`]: https://docs.rs/io-reactor/0.5.2/reactor/poller/trait.Poll.html
[#10 for `mio`]: https://github.com/rust-amplify/io-reactor/issues/10
[#9 for `polling`]: https://github.com/rust-amplify/io-reactor/issues/9
[#8 for `epoll`]: https://github.com/rust-amplify/io-reactor/issues/8
[`std::os::fd::raw::AsRawFd`]: https://doc.rust-lang.org/nightly/std/os/fd/raw/trait.AsRawFd.html
[only dependent is `radicle-node`]: https://crates.io/crates/io-reactor/reverse_dependencies
[mio reverse dependencies]: https://crates.io/crates/mio/reverse_dependencies
[tokio reverse dependencies]: https://crates.io/crates/tokio/reverse_dependencies
[`a10`]: https://crates.io/crates/a10
[`io_uring`]: https://en.wikipedia.org/wiki/Io_uring
[I/O rings on Windows]: https://learn.microsoft.com/en-us/windows/win32/api/ioringapi/
[`mio::Token`]: https://docs.rs/mio/1.0.4/mio/struct.Token.html
[`mio::net`]: https://docs.rs/mio/1.0.4/mio/net/index.html
[`std::net`]: https://doc.rust-lang.org/stable/std/net/index.html
[noted by cloudhead]: https://cloudhead.io/popol/

#### Building `radicle-node` on Windows

The efforts to migrate `radicle-node` to use `mio`, alongside changes that fixed
path canonicalization and supporting Windows pipes, have allowed developers to
build `radicle-node` on Windows.

We encourage users to try out Radicle on Windows by building from source. At the
time of writing, there may be undiscovered issues, since this is a nascent time
for `radicle-node` on Windows. Please report any issues you see via `rad issue`
or on our [Zulip](https://radicle.zulipchat.com).

#### Rust MSRV Update to 1.85

For those who are developing on top of the `heartwood` crates, it is important
to note that the Minimum Supported Rust Version (MSRV) is now 1.85.

### New Features

#### Argument Parsing via `clap`

`rad` now uses the `clap` crate for parsing its command-line arguments. This
brings a brand new look to the help output for the `rad` CLI, and ensures that
we do not miss documenting options when they are added. Note that this does
affect error reporting, as they are now reported by `clap` when parsing fails.

#### Shell Completions

With the introduction of `clap`, this helped with the introduction of a command
`rad completion` to emit shell completions for static information.

#### systemd Credentials for `radicle-node`

`radicle-node` now supports systemd Credentials (refer to
<https://systemd.io/CREDENTIALS> for more information) to load:
    1. The secret key, in addition to the commandline argument `--secret`
       (higher priority than the credential) and the configuration file (lower
       priority than the credential). The identifier of the credential is
       "xyz.radicle.node.secret".
    2. The optional passphrase for the secret key, in addition to the
       environment variable `RAD_PASSPHRASE` (lower priority than the
       credential). The identifier of the credential is
       "xyz.radicle.node.passphrase".
- Symbolic references can now be handled by canonical references by coding them
  in the payload `xyz.radicle.crefs` under the key `symbolic`.

### Fixed Bugs

#### Fix Bootstrapping

The IP (both IPv4 and IPv6) and the Tor onion addresses were specified for the
bootstrap nodes. When a new user came to using Radicle, there was a chance that
their setup did not support IPv6 or Tor, resulting in a failure to connect to
one of those addresses. The node does not know how to try a follow-up address,
for the moment, so we have decided to skip Tor addresses when it is not
configured, and removed the IP addresses in favor of the DNS names.

## 1.5.0

### Release Highlights

#### Better Support for Bare Repositories

[gitrepository-layout]: https://git-scm.com/docs/gitrepository-layout/2.49.0

Some improvements to supporting bare repositories have been made for `rad` and
`git-remote-rad`. For `rad`, the `rad clone` command has learned a new flag
`--bare`, which clones the repository into a bare repository, as opposed to
having a working tree (see [gitrepository-layout]).

`git-remote-rad` (our Git remote helper), also learned to better handle bare
repositories, when using `git push` and `git fetch` with a `rad://` remote.

For `jj` users, this begins to unlock being able to use `jj` without co-location
of the Git repository. Further improvements to interoperability with `jj` are
in progress and will be released in future versions.

#### Introducing the `patch.branch` Option

Continuing on the theme of making `jj` users happy, `git-remote-rad` can now
handle the option `-o patch.branch[=<name>]`. When the option is passed without
a name, i.e. `-o patch.branch`, an upstream branch will be created which is
named after the patch being created – `patches/<PATCH ID>`. Alternatively, the
`<name>` value is used if supplied.

This allows you to specify if you want a tracking branch (or bookmark in `jj`)
for the patch. This means that you can avoid using `rad patch checkout`.

### Improved `rad patch show`

The `rad patch show` command has received some love by improving its output. The
`Base` of the patch is now always output, where before it was behind the
`--verbose` flag.

The previous output would differentiate "updates", where the original author
creates a new revision, and "revisions", where another author creates a
revision. This could be confusing since updates are also revisions. Instead, the
output shows a timeline of the root of the patch and each new revision, without
any differentiation. The revision identifiers, head commit of the revision, and
author are still printed as per usual.

#### Structured Logging

The `radicle-node` has learned to output structure logging using the new
`--log-logger structured` and `--log-format json` option pairs. If they are not
specified, then the logging will remain the same as per usual.

#### Deprecations in `rad`

It is important to note that we are now emitting deprecation and obsoletion
warnings for several `rad` commands and options.

For `rad diff`, the whole command is deprecated, and `git diff` should be used
instead. It is better to use the tools that already exist in this case.

The option `rad self --nid` was deprecated in favor of `rad node status --only nid`.
The reason for this is that we will be making efforts to separate the cryptographic
identity of user and node.
For this case, the node will – in a future version – read the location of the
secret key to use from configuration or arguments at runtime. This means that a
running node is required to report the correct Node ID – and the command cannot
rely on the default location, which is shared with the user.

The options `rad patch review [--patch | --delete]` are marked as obsolete,
since their functionality never worked as intended. Reviews are something that
requires more research and time to implement. These commands will likely be
removed before a next major release, since their lack of functionality is
confusing.

### Deprecations

- The option `rad self --nid` was deprecated in favor of `rad node status --only nid`
- `rad diff` was deprecated in favor of using `git diff`
- `rad patch review --patch` and `rad patch review --delete` are made obsolete.
  This functionality never worked as intended, and may be removed before the
  next major release.
- The option `radicle-node --log` was deprecated in favor of
  `radicle-node --log-level` to be in line with `--log-logger` and `--log-format`.

### New Features

- `rad clone` now supports the flag `--bare` which works analogously to
  `git clone --bare`.
- `rad patch show` now has improved output. It does not distinguish between the
  original author's updates and other updated, each update is marked as
  `Revision`, and the general output is cleaned up. It also shows `Base` by
  default without the `--verbose` flag.
- `rad init --setup-signing` now works on bare repositories.
- `git-remote-rad` now correctly reports the default branch to Git by listing
  the symbolic reference `HEAD`.
- `rad status` learned a new option `--only nid` for printing the Node ID.
- The remote helper has learned a new server option `patch.branch[=<name>]`.
  This will create an upstream branch when creating the branch. This upstream
  can then be used for updating the patch, post creation.
- `radicle-node` has learned `--log-logger structured` and `--log-format json`
  options. The node will output its logs in a structured, JSON format when
  specified.

### Fixed Bugs

- The `rad` CLI now uses [indicatif](https://crates.io/crates/indicatif) for
  emitting progress spinners. This fixes an issue when the terminal size was
  too small for the spinner line. It also fixes when there is a user interrupt,
  the cursor would disappear.
- The remote helper will no longer attempt to verify Git hooks twice, when
  performing a `git push`.
- The default Git remote options, when using `rad remote`, now set `pruneTags`
  to prevent canonical tags from being pruned from the working copy of the
  repository's `refs/tags`.
- `rad init --setup-signing` now works in combination with `--existing`.

## 1.4.0

### Release Highlights

#### systemd service hardening

Running `radicle-node` as systemd service using our service files, will now run the service with some hardening options enabled.
This work includes some trivial sandboxing options in the provided service files and lead users to `systemd-analyze security`.

While being a trivial change and far from a secure service it is an improvement and may push downstream packagers and / or users to add even a bit of sandboxing.

#### Path to Windows

We continued working on Windows support for Radicle and made some progress on the node implementation.
As `std::os::unix` is obviously not available on Windows, we resorted to using the `winpipe` crate.
This crate implements a very similar API to `std::os::unix` but for named pipes.
The node has learned how to use named pipes when for the control socket when on Windows architecture.

#### Bootstrapping Improvements

When you start a fresh node, it'll need to have at least one seed that it can bootstrap from.
We do this by using `iris.radicle.xyz` and `rosa.radicle.xyz` as bootstrap nodes.
With this release, a node can now connect to them when DNS is not available or a connection via Tor is desired.

#### Improvements to `rad cob log`

The rad cob log command learned two new options, `--from` and `--to`.
These take a commit SHA that correspond to a COB operation,
and allows you to limit the log to start from or end the log at those operations, respectively.

#### Improvements to rad sync

We now use a more suitable symbol in rad sync status for the status:

✗ Hint:
   ? … Status:
       ✓ … in sync          ✗ … out of sync
       ! … not announced    • … unknown

This aligns closer with the rad node status output. As well as this,
the Tip column was renamed to SigRefs, since the term Tip was too ambiguous.

The internal logic of rad sync --announce was improved by writing more tests and finding edge cases to fix.
Included in these improvements is changing the target behavior.
Before, the announcements would attempt to reach the preferred seeds target and the replication factor.
Now, it tries to reach the preferred seeds and falls back to the replication factor.

#### Human Oriented Panics

The `rad` CLI now prints a more human-friendly message when it encounters a panic.

#### Notable Crate Changes

- Introduce a new module that provides an API for iterating over a COB's operations, given a range of commits
- Remove `anyhow` from `radicle-term` and `radicle-node`
- BREAKING: Removed `radicle::node::DEFAULT_SOCKET_NAME`, use `radicle::profile::Home::socket` instead
- BREAKING: Add a node event for canonical reference updates

### Fixed Bugs

- Fix panic when reading from SQLite database fails

## 1.3.1 - 2025-09-04

### Fixed Bugs

#### Fixed Panics

Two instances of panics were fixed in this release.

The first, and most important, was a panic around serializing wire messages.
There is a strict size limit on the protocol messages that we control. However,
this size limit is not intended to be imposed on Git streams, for example during
fetching from other nodes. We incorrectly placed a check for this size limit in
the `serialize` function, which meant it would panic for some Git fetches. This
was fixed by moving the check elsewhere, while also improving the code so we do
not make that mistake again.

The second involved using the `read` method from the `sqlite` crate. This method
calls `try_read` and `unwrap`s the `Result`, which would cause a panic. We have
replaced the calls to `read` with `try_read` to more gracefully handle the
error.

## 1.3.0 - 2025-08-12

### Release Highlights

#### Canonical References

Introduce canonical reference rules via a payload entry in the identity
document. The payload is identified by `xyz.radicle.crefs`, and the payload
currently contains one key `rules`, which is followed by the set of rules. For
each rule, there is a reference pattern string to identify the rule, which in
turn is composed of the `allow` and `threshold` values. The canonical reference
rules are now used to check for canonical updates. The rule for the
`defaultBranch` of an `xyz.radicle.project` is synthesized from the identity
document fields: `threshold` and `delegates`. This means that a rule for that
reference is not allowed within the rule set. This checked when performing a
`rad id update`.

#### Introducing `radicle-protocol`

This set of changes is mostly cosmetic for the time being. A new crate,
`radicle-protocol`, was introduced to provide a home for a sans I/O
implementation of the Radicle protocol. The crate currently defines the inner
workings of the protocol, and `radicle-node` depends on this.

Note here that we switched to use the `bytes` crate, and we witnessed a panic
from this crate while using a pre-release. It has not showed up again, but we
introduced the use of backtraces to help identify the issue further. So, please
report a backtrace if the `radicle-node` stops due to this issue.

### Path to Windows

We made an effort to start paving some of the way to being able to use Radicle
on Windows. The first step was taken for this, and you can now use the `rad` CLI
on a Windows machine – without WSL.

Currently, `radicle-node` is still not compatible with Windows.
However, the sans I/O approach mentioned above will provide a way
forward for implementing a `radicle-node` that works on Windows, and we will
continue to look into other fixes required for getting full Windows support.

#### Display Full Node IDs

Node IDs and node addresses have improved formatting. The CLI will output
shortened forms of NIDs and addresses when the output is transient, and the full
form where it is presented to the user. This will allow you to be able to copy
and paste these identifiers.

### New Features

- Canonical reference rule in the identity payload, identified by
  `xyz.radicle.crefs`.
- The `git-remote-rad` executable can now be called from bare repositories and
  can push any kind of Git revision, greatly improving the experience for users
  of `jj`.
- The pinned repositories now maintain their insertion order.
- Improved error reporting during canonical reference calculations. This will
  provide users with more information on error cases that can occur when
  computing canonical references.
- When running `rad init` the default value for the `defaultBranch` of the
  repository is now by provided the branch you are on or the Git configuration
  option `init.defaultBranch`.

### Fixed Bugs

- Connection attempts will now return an error if they fail. Before the change,
  the connection attempts would timeout.

## 1.2.0 - 2025-06-02

### Release Highlights

#### Improved Performance of Repository Initialization

There has been a huge improvement in initialising larger repositories. This was, unfortunately, due to `libgit2` being a lot slower than `git` when performing file protocol push and fetches.

#### Better `rad sync` Output

There has been a concerted effort to improve the fetching and announcing output when using `rad sync`. This also helped us improve `rad clone` which should not include many error messages, while also succeeding.

### New Features

#### CLI

- Output JSON lines for `rad cob`
- Allow showing multiple COBs at once
- Improvements to help documentation
- The full set of actions for patches are now available via `rad patch`
- Better error context when `ssh-agent` connection fails
- The remote helper will print `git range-diff`s when creating new patch revisions
- `rad seed` and `rad unseed` can now take multiple RIDs
- `rad cob [create | update]` have been added
- `rad config schema` for emitting a JSONSchema of the configuration
- Better syntax highlighting
- `rad cob show` handles broken pipes
- Avoiding obtaining a signer when it is not necessary
- Print node addresses when syncing

#### Library

- Patch revisions can now be labelled and resolve comments
- Issues can be listed by status
- Extend the set of emojis that are supported
- Provide an API to do a reverse lookup from aliases to NIDs
- Use `signals_receipts` crate for improved signal handling
- Integrate more up-to-date Gitoxide crates
- Ensuring an MSRV of 1.81

## 1.1.0 - 2024-12-05

### Release Highlights

#### Database Migration

This release includes a migration of the COB database to version 2. The
migration is run automatically when you start your node. If you'd like to run
it manually, use `rad cob migrate`.

#### CLI

* A new `--edit` flag was added to the `rad id update` command, to make changes
  to an identity document from your editor.
* A new `--storage` flag was added to `rad patch cache` and `rad issue cache`
  that operates on the entire storage, instead of a specific repository.
* When fetching a repository with `--seed` specified on the CLI, we now try to
  connect to the seed it if not already connected.
* A new set of sub-commands were added to `rad config`, for directly modifying
  the local Radicle configuration. See `rad config --help` for details.
* Repositories are now initialized with a new refspec for the `rad` remote, that
  ensures that tags are properly namespaced under their remote.
* A new `--remote <name>` flag was added to `rad patch checkout` and `rad patch
  set` to set the remote for those commands. Defaults to `rad`.
* The `RAD_PASSPHRASE` variable is now correctly treated as no passphrase when
  empty.

#### Git Remote Helper

* The `GIT_DIR` environment variable is no longer required for listing refs via
  the remote helper. This means the commands can be run outside of a working
  copy.
* Fixed a bug where the wrong commit was used in the Patch COB when merging
  multiple patches with a single `git push`, resulting in some merged patches
  showing as unmerged.

#### Collaborative Objects (COBs)

* Fixed compatibility with certain old patches that contained empty reviews.
* Added a new `review.edit` action to the `xyz.radicle.patch` COB, for editing
  reviews.

#### Node

* When fetching a repository, the fetch would fail if the canonical branch could
  not be established. This is no longer the case, allowing the user to handle the problem
  locally.
* When fetching a repository, we no longer fail a fetch from a peer that is
  missing a reference to the default branch.
* Private RIDs that could sometimes leak over the gossip protocol no longer do.
  Note that this only affected the identifiers, not any repository data.

#### Protocol

* A new `rad/root` reference is added to the list of signed references
  (`rad/sigrefs`). This prevents a possible reference grafting attack.
