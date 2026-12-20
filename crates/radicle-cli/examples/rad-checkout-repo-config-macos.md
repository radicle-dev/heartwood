```
$ cd heartwood
```

View the repository configuration:

```
$ cat .git/config
[core]
	bare = false
	repositoryformatversion = 0
	filemode = true
	ignorecase = true
	precomposeunicode = true
	logallrefupdates = true
[push]
	default = upstream
[remote "rad"]
	url = rad://[rid_key=:repo]
	fetch = +refs/heads/*:refs/remotes/rad/*
	fetch = +refs/tags/*:refs/remotes/rad/tags/*
	pushurl = rad://[=repo]/[=alice]
[branch "master"]
	remote = rad
	merge = refs/heads/master
```
