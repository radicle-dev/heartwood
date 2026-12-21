Clone the SHA-256 project through the Radicle remote helper:

```
$ git clone --quiet "$URL" clone
$ git -C clone rev-parse --show-object-format
sha256
$ git -C clone cat-file -t HEAD
commit
```
