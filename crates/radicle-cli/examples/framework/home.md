```
$ mkdir bin
$ cd bin
$ touch file.bin
```

``` ~bob
$ rad self --did
did:key:[=bob]
$ pwd
[..]/bob/work
$ mkdir src
$ cd src
$ pwd
[..]/bob/work/src
```

``` ~alice
$ rad self --did
did:key:[=alice]
$ pwd
[..]/alice/work
```

``` ~bob
$ pwd
[..]/bob/work/src
```

```
$ ls
file.bin
```
