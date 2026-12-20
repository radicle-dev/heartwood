Alice creates an annotated tag and pushed to her `rad` remote:

``` ~alice
$ touch LICENSE
$ git add LICENSE
$ git commit -am "Add LICENSE"
[master [base16{7}=:license]] Add LICENSE
 1 file changed, 0 insertions(+), 0 deletions(-)
 create mode 100644 LICENSE
$ git tag v1.0 -a -m "Release v1.0"
```

``` ~alice (stderr)
$ git push rad v1.0
✓ Synced with 1 seed(s)
To rad://[rid_key=:repo]/[=alice]
 * [new tag]         v1.0 -> v1.0
```

Since the `rad` remote is set up to push `tags` using the refspec:

~~~
fetch = +refs/tags/*:refs/remotes/<name>/tags/*
~~~

there's no need to use the `--tags` flag. In fact, we avoid fetching tags into
the global `tags` namespace to keep tags for each remote separate. This is
achieved by also adding the following option to the remote configuration:

~~~
tagOpt = --no-tags
~~~

Bob fetches the tag from Alice, by adding her as a remote:

``` ~bob
$ cd heartwood
$ rad remote add [=alice] --name alice
✓ Follow policy updated for [=alice] (alice)
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
✓ Remote alice added
✓ Remote-tracking branch alice/master created for [=alice]
```

Bob is able to fetch Alice's tag into his working copy, and they're fetched
under the `alice` remote:

``` ~bob (stderr)
$ git fetch alice
From rad://[=repo]/[=alice]
 * [new tag]         v1.0       -> alice/tags/v1.0
```

Alice forcefully creates a new version of the tag (let's say she made
a mistake):

``` ~alice
$ git commit --allow-empty -m "Release: v1.0"
[master [base16{7}=:release]] Release: v1.0
$ git tag v1.0 -f -a -m "Release v1.0"
Updated tag 'v1.0' (was [base16{7}=:old_tag])
```

``` ~alice (stderr)
$ git push rad v1.0 -f
✓ Synced with 1 seed(s)
To rad://[=repo]/[=alice]
 + [=old_tag]...[base16{7}=:new_tag] v1.0 -> v1.0 (forced update)
```

We ensure that Bob is still able to fetch from Alice and get the new
update of the tag:

``` ~bob
$ rad sync -f
Fetching rad:[=repo] from the network, found 1 potential seed(s).
✓ Target met: 1 seed(s)
🌱 Fetched from [=alice]
```

``` ~bob (stderr)
$ git fetch alice -f
From rad://[=repo]/[=alice]
   [=license]..[=new_tag]  v1.0       -> alice/tags/v1.0
```
