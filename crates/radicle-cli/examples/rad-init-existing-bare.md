Let's clone a regular repository via plain Git:
```
$ git clone --bare $URL heartwood
$ cd heartwood
$ git rev-parse HEAD
[oid=:base]
```

We can see it's not a Radicle working copy:
``` (fail)
$ rad .
✗ Error: Current directory is not a Radicle repository
```

Let's pick an existing repository:
```
$ rad inspect --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji
rad:["z42hL2jL4XNk6K8oHQaSWfMgCL7ji"=:repo]
```

And initialize this working copy as that existing repository:
```
$ rad init --setup-signing --existing rad:[=repo]

Configuring Radicle signing key SHA256:UIedaL6Cxm6OUErh9GQUzzglSk7VpQlVTI1TAFB/HWA…

✓ Signing configured in [..]/heartwood/config
! Not writing .gitsigners file.
✓ Initialized existing repository rad:[=repo] in [..]/heartwood/..
```

The warning about not writing `.gitsigners` is expected, as this requires a
working directory, which a bare repository does not have.

We can confirm that the working copy is initialized:
```
$ rad .
rad:[=repo]
$ git remote show rad
* remote rad
  Fetch URL: rad://[=repo]
  Push  URL: rad://[=repo]/[=alice]
  HEAD branch: master
  Remote branch:
    master new (next fetch will store in remotes/rad)
  Local ref configured for 'git push':
    master pushes to master (up to date)
```
