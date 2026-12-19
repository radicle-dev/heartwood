Create an issue from two JSON actions. The first comment supplies its description.
The ordinary issue list should include the new issue immediately.

``` ./issue.jsonl
{"type":"comment","body":"Check both copies"}
{"type":"edit","title":"Read both seeds"}
```

```
$ rad cob create --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --type xyz.radicle.issue --message "Create issue" issue.jsonl
[..]
$ rad issue list
...
[..]Read both seeds[..]
...
```

For a patch, push the proposed commit to a branch first so that the project
already contains both the base and the proposed head.

```
$ git checkout -b changes
$ touch README.md
$ git add README.md
$ git commit --message "Add README, just for the fun"
[changes [base16{7}=:short]] Add README, just for the fun
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 README.md
$ git push rad changes
$ git rev-parse master changes
[oid=:base]
[oid=:head]
```

The actions name both commits. Here we fill them into a template:

``` ./patch.template
{"type":"revision","description":"Check the instructions","base":"BASE","oid":"HEAD"}
{"type":"edit","title":"Add instructions","target":"delegates"}
```

```
$ sh -c "sed -e s/BASE/[=base]/ -e s/HEAD/[=head]/ patch.template > patch.jsonl"
$ rad cob create --repo rad:z42hL2jL4XNk6K8oHQaSWfMgCL7ji --type xyz.radicle.patch --message "Create patch" patch.jsonl
[..]
$ rad patch list
...
[..]Add instructions[..][=short][..]
...
```
