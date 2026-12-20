Initializing a new identity with `rad-auth`.
The example below is run with `RAD_PASSPHRASE` set.

```
$ rad auth --alias "alice"

Initializing your Radicle 👾 identity

✓ Creating your Ed25519 keypair…
✓ Your Radicle DID is did:key:[nid=:alice]. This identifies your device. Run `rad self` to show it at all times.
✓ You're all set.

✗ Hint: install ssh-agent to have it fill in your passphrase for you when signing.

To create a Radicle repository, run `rad init` from a Git repository with at least one commit.
To clone a repository, run `rad clone <rid>`. For example, `rad clone [rid=:repo]` clones the Radicle 'heartwood' repository.
To get a list of all commands, run `rad`.
```

You can get the above information at all times using the `self` command:

```
$ rad self --did
did:key:[=alice]
```

You can also show your alias:

```
$ rad self --alias
alice
```
