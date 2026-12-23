# ❤️🪵

*Radicle Heartwood Protocol & Stack*

Heartwood is the third iteration of the Radicle Protocol, a powerful
peer-to-peer code collaboration and publishing stack. The repository contains a
full implementation of Heartwood, complete with a user-friendly command-line
interface (`rad`) and network daemon (`radicle-node`).

Radicle was designed to be a secure, decentralized and powerful alternative to
code forges such as GitHub and GitLab that preserves user sovereignty
and freedom.

See the [Radicle home page](https://radicle.dev/) for general
information, and the [Zulip chat](https://radicle.zulipchat.com/) to
talk to the project.

See the [Protocol Guide](https://radicle.dev/guides/protocol) for an
in-depth description of how Radicle works.

## Installation

**Requirements**

* *Linux* or *Unix* based operating system.
* Git 2.47 or later
* OpenSSH 9.5 or later with `ssh-agent`

### 📀 From binaries

> Requires `curl` and `tar`.

Run the following command to install the latest binary release:

    curl -sSf https://radicle.dev/install | sh

Or visit our [download](https://radicle.dev/download) page.

### 📦 From source

> Requires the Rust toolchain.

You can install the Radicle stack from source, by running the following
commands from inside this repository:

    cargo install --path crates/radicle-cli --force --locked --root ~/.radicle
    cargo install --path crates/radicle-node --force --locked --root ~/.radicle
    cargo install --path crates/radicle-remote-helper --force --locked --root ~/.radicle

Or directly from our seed node:

    cargo install --force --locked --root ~/.radicle \
        --git https://seed.radicle.dev/z3gqcJUoA1n9HaHKufZs5FCSGazv5.git \
        crates/radicle-cli crates/radicle-node crates/radicle-remote-helper

Support for Git repositories that use SHA-256 is experimental and
disabled by default. To try it, add `--features unstable-sha256` when
installing the CLI, node and remote helper. We welcome
[feedback](#feedback) on your experience.

## Running

*Systemd* unit files are provided for the node under the `/systemd` folder.
They can be used as a starting point for further customization.

For running in debug mode, see [HACKING.md](HACKING.md).

## Feedback

If you have feedback, feel free to create issues using `rad issue`, join
[our Zulip][zulip], or email [feedback@radicle.dev][mail-feedback].
Emails sent to this address are [automatically posted][zulip-help-email] to
[our **public** #feedback channel on Zulip][zulip-feedback], revealing the
[`From` header][rfc2822s3.6.2] (which usually contains your name and email
address). This allows us to discuss your feedback on Zulip, and, if necessary,
respond to you via email.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) and [HACKING.md](HACKING.md) for an
introduction to contributing to Radicle.

## Packages

Community members maintain packages for various package managers.
This makes it a lot easier to install Radicle and allows tighter
integration of Radicle with various distributions. Thanks!

### APT (Debian, etc.)

See <https://radicle.dev/apt/>
and <rad:z2nDKoCF4hg6xVrv7v93LmWHDJKUr>
maintained by [Lars Wirzenius](https://liw.fi) and [Richard Levitte](https://richard.levitte.org)

### Arch

See [archlinux.org/packages](https://archlinux.org/packages/?q=radicle)
and [gitlab.archlinux.org](https://gitlab.archlinux.org/archlinux/packaging/packages/radicle)
maintained by [tippfehlr](https://tippfehlr.dev) and [kpcyrd](https://vulns.xyz).

### NixOS

See [search.nixos.org/packages](https://search.nixos.org/packages?query=radicle)
and [search.nixos.org/options](https://search.nixos.org/options?query=services.radicle)
maintained by [@NixOS/radicle](https://github.com/orgs/NixOS/teams/radicle).

Also see [home-manager-options.extranix.com](https://home-manager-options.extranix.com/?query=radicle)
for usage with home-manager.

## License

Radicle is distributed under the terms of both the MIT license and the Apache License (Version 2.0).

See [LICENSE-APACHE](LICENSE-APACHE) and [LICENSE-MIT](LICENSE-MIT) for details.

[zulip]: https://radicle.zulipchat.com/
[zulip-feedback]: https://radicle.zulipchat.com/#narrow/channel/392584-feedback
[zulip-help-email]: https://talently.zulip.com/help/message-a-channel-by-email
[mail-feedback]: mailto:feedback@radicle.dev
[rfc2822s3.6.2]: https://datatracker.ietf.org/doc/html/rfc2822#section-3.6.2
