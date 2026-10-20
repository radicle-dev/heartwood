# Threat model

## Project and security goals

Heartwood implements Radicle's peer-to-peer code collaboration protocol. It
includes the `radicle-node` daemon, the `rad` CLI, the `git-remote-rad` Git remote
helper, and the libraries they share. Nodes discover peers and repositories
through gossip and replicate Git repositories, including collaborative objects
(COBs) such as issues, patches, reviews, and repository identities.

The Dockerfile checks out the Markdown sources of all Radicle guides from the
website's Git repository during the image build. Read these local copies offline:

- [Quick start](/opt/radicle.dev/guides/quick-start.md)
- [User guide](/opt/radicle.dev/guides/user.md)
- [Protocol guide](/opt/radicle.dev/guides/protocol.md)
- [Seeder guide](/opt/radicle.dev/guides/seeder.md)

Use the source in this checkout to determine actual behavior. The properties
below are audit targets, not assertions that the implementation enforces them.

- Node identities are Ed25519 public keys. Anyone can create identities without
  permission; completing a handshake or producing a valid signature does not
  make a peer or its data trustworthy.
- A repository identifier anchors its identity history. Identity updates and
  canonical repository state must respect the applicable delegate and signature
  threshold rules. Signed refs must bind published references to the correct
  author's namespace and objects. A relay must not be able to impersonate an
  author or substitute another repository's identity.
- Repository data and COB operations must be validated before being accepted as
  authoritative. A valid signature proves authorship, not that a payload is
  harmless or that the author is authorized to perform every operation.
- Private repository access must respect the verified identity's delegates and
  allow list. Seeding, following, and blocking policies must be applied at the
  relevant boundaries, including concurrent requests and policy changes.
- Untrusted peers and repository contents must not execute code, expose secret
  keys, write outside their intended storage locations, or corrupt unrelated
  repositories. Nodes should bound work and resource use caused by peers.

The "Transport Encryption & Privacy" section of the
[protocol guide](/opt/radicle.dev/guides/protocol.md) warns of a protocol
vulnerability. Do not assume it has been resolved in this checkout. The current
transport uses Noise XK through Cyphernet and Heartwood's own reactor/session
adapters. Verify authentication and protection of actual application traffic
after the handshake, across all read and write paths;
successful handshakes alone are not evidence of encryption or integrity.

## Attackers and untrusted inputs

Consider unauthenticated network clients, authenticated malicious peers using
their own keys, dishonest seeds and relays, and on-path attackers. Assume an
attacker can open multiple connections and create multiple identities. State
when an attack additionally requires following a peer, seeding a repository,
opening a patch, or authorizing access to a private repository.

Untrusted input includes:

- Handshake bytes, encrypted records, frames, stream identifiers, length fields,
  partial reads and writes, EOFs, disconnects, and message ordering.
- Gossip announcements, signatures, timestamps, aliases, user agents,
  inventories, advertised addresses, subscriptions, and reference updates,
  including correctly signed but malicious values and replayed messages.
- Git protocol requests and responses, packfiles, object graphs, reference
  names, signed refs, identity documents and their histories, and COB operations.
  A repository fetched from a trusted peer may still contain hostile material
  authored by someone else.
- Repository names and descriptions, filenames, URLs, diffs, comments, and other
  content processed or displayed by the CLI or passed to Git and other programs.
  Local commands can cross a security boundary when they process remote content.

## Audit priorities and scope

All first-party code in this repository is in scope. Prioritize:

1. **Transport and protocol:** `crates/radicle-node/src/wire.rs`, the node's
   reactor and worker code, and `crates/radicle-protocol`. Check authentication,
   established-session protection, decoding limits, multiplexing, replay and
   freshness handling, connection lifecycle races, backpressure, timeouts, and
   resource accounting. Inspect both inbound and outbound paths.
2. **Replication and storage:** `crates/radicle-fetch` and the identity, Git, and
   storage modules in `crates/radicle`. Check repository identity anchoring,
   signed-ref verification, delegate thresholds, namespace ownership, rollback
   and pruning behavior, and validation before publishing fetched state. Failed
   or interrupted fetches must not leave unauthorized state authoritative.
3. **Authorization and collaborative objects:** identity visibility and
   serving decisions, node policies, `crates/radicle-cob`, and
   `crates/radicle/src/cob`. Check operation authorship, permissions, causal
   dependencies, identity transitions, and cache behavior on adversarial data.
4. **Local consumers and keys:** `crates/radicle-cli`,
   `crates/radicle-remote-helper`, `crates/radicle-crypto`, and supporting crates.
   Check path and argument handling, subprocess invocation, terminal control
   sequences, key storage, and signing requests influenced by remote data.

Tests, examples, fixtures, and simulation code are useful for reproduction.
Production-reachable behavior has priority over bugs confined to test helpers.
Dependency code can be inspected to understand a first-party flaw, but identify
the Heartwood root cause and distinguish dependency-only findings.

## Expected trust boundaries and limitations

- Public repositories and public gossip are intended to be shared. Visibility
  of public data is not itself a confidentiality failure. Radicle does not
  promise anonymity or conceal all traffic metadata.
- Authorized recipients can retain and redistribute private repository data.
  Revoking access cannot erase copies already obtained. Changing a previously
  public repository to private cannot recall its published contents. Private
  visibility is not encryption of local storage.
- The local control socket, local configuration, and local Git configuration
  rely on operating-system access controls. Do not assume arbitrary local
  processes with the user's permissions are isolated from the user's node.
  Remote paths into these interfaces or inadequate access permissions still
  matter.
- Compromised signing keys and malicious actions within an author's legitimate
  permissions are not signature bypasses. Look for actions outside those
  permissions, confusion about the signer, or failures of threshold validation.
- Intentionally running code from a repository, including its build scripts,
  is different from execution caused merely by receiving, inspecting, or
  checking out data. Identify the exact action and trust boundary in a report.

These limits do not exclude attacks through malicious authenticated peers,
correctly signed inputs, or normal user workflows. Avoid findings based solely
on theoretical panics, hostile local configuration, or direct calls to internal
APIs with states an attacker cannot cause. Demonstrate the reachable path.

## Exercising the code offline

The scanner image contains the checkout at `/src`, the Rust toolchain selected
by `rust-toolchain.toml`, and Cargo's dependency sources in `/opt/cargo`.
`CARGO_NET_OFFLINE=true` is set. Debug binaries (`rad`, `radicle-node`, and
`git-remote-rad`) are in `/src/target/debug` and on `PATH`. Compiled examples
are in `/src/target/debug/examples`, and library test executables for the
packages listed below are in `/src/target/debug/deps`. Other test suites,
including CLI integration tests and documentation tests, compile on demand
using the cached dependencies. Symbols, assertions, and frame pointers are
kept. Cargo is configured to use at most two build jobs.

Run commands from `/src`. To repeat the workspace build:

```sh
cargo build --frozen --workspace --all-features --lib --bins --examples
```

The image build runs the library tests for `radicle`, `radicle-crypto`,
`radicle-node`, and `radicle-protocol`, with all features enabled. This includes
the node's end-to-end tests. Test failures fail the image build; the Dockerfile
does not impose a test timeout or convert failures into warnings. To repeat
these tests:

```sh
cargo test --frozen --lib --all-features \
  --package radicle \
  --package radicle-crypto \
  --package radicle-node \
  --package radicle-protocol
```

The node's unit tests and simulator exercise service inputs without real
network I/O. Its end-to-end tests in `crates/radicle-node/src/tests/e2e.rs`
exercise real local nodes, handshakes, and replication. For example:

```sh
timeout 300s cargo test --frozen --package radicle-node --all-features --lib tests::e2e::replication -- --exact --nocapture
```

CLI integration tests use the transcript fixtures in
`crates/radicle-cli/examples` and the harness in `crates/radicle-cli/tests`.
The harness builds helper binaries on demand and, unless `CARGO_TARGET_DIR`
is set, places them in `/src/crates/radicle-cli/target/debug`.
The basic init test is normally ignored because other tests include it; run it
explicitly with:

```sh
timeout 300s cargo test --frozen --package radicle-cli --all-features --test commands commands::init::rad_init -- --exact --ignored --nocapture
```

For the full suite, use `cargo test --frozen --workspace --all-features`.
Ignored tests are not included by default. Git, OpenSSH, and `jq` are installed;
optional Jujutsu integration tests return early when `jj` is unavailable.
No external seeds, Tor or I2P services, or systemd manager are provided.

Prefer a regression test in the existing harness or a small runnable Rust
example. For transport findings, use a real handshake and show the bytes or
behavior on the established connection. For authorization and integrity
findings, show the unauthorized data obtained or the invalid state accepted.

Keep reproductions local, with temporary profiles and repositories. The test
harnesses provide isolated nodes. For manual experiments, use a separate
`RAD_HOME` per node, loopback listen addresses, empty `preferredSeeds` and
`node.connect`, `node.network` set to `test`, and `node.peers.type` set to
`static`, as described in [HACKING.md](../HACKING.md). Use disposable test keys.

## Severity

Rate demonstrated security impact and realistic preconditions, rather than the
presence of an `unsafe` block, assertion, or unchecked allocation alone.

| Severity | Guidance |
| --- | --- |
| Critical | Demonstrated remote code execution or systemic compromise of the network's identity or repository trust guarantees. Explain required interaction and how broadly the attack applies. |
| High | Substantial authentication or authorization bypass, signing-key exposure, unauthorized disclosure of private repository data, or acceptance of forged repository state or unauthorized COB operations. |
| Medium | Ordinary remotely triggered daemon crashes, hangs, or resource exhaustion, and security failures with limited impact or substantial prerequisites. Availability attacks may be high or critical when cheap repetition, persistence, amplification, or network-wide effects justify it. |
| Low | Bounded minor security effects or defense-in-depth issues with a clear security consequence and no substantial loss of confidentiality, integrity, or availability. |

For denial of service, measure attacker effort, victim resources, duration,
recovery requirements, and whether an established session or repository
selection is required. Distinguish ordinary work proportional to accepted data
from an exploitable failure to enforce a resource boundary.

## Reports and proposed fixes

Include the affected revision, relevant source locations, attacker capabilities
and prerequisites, violated security property, root cause, and demonstrated
impact. Provide exact offline reproduction commands and expected versus actual
results, including relevant logs or wire evidence. State what was reproduced
and what remains an inference; report test failures and skipped coverage.

Group manifestations of the same root cause into one report, while documenting
distinct reachable paths and impacts. Use separate reports for independent root
causes. Use the repository documentation and the local protocol guide when
identifying duplicates, and state when a suspected duplicate cannot be confirmed
offline. Do not dismiss a finding merely because a related issue is known.

Prefer a minimal fix with a regression test that fails before the fix and
passes afterward. Preserve protocol and storage compatibility where possible,
and explain any required change. Keep unrelated cleanup out of the patch.
