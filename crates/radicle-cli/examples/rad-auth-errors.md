Note that aliases must not be longer than 32 bytes, or you will get an error.
There are other rules as well:

``` (stderr) (fail)
$ rad auth --alias "this-alias-is-longer-than-32-bytes"
error: invalid value 'this-alias-is-longer-than-32-bytes' for '--alias <ALIAS>': alias cannot be greater than 32 bytes

For more information, try '--help'.
```

``` (stderr) (fail)
$ rad auth --alias "john doe"
error: invalid value 'john doe' for '--alias <ALIAS>': alias cannot contain whitespace or control characters

For more information, try '--help'.
```

``` (stderr) (fail)
$ rad auth --alias ""
error: invalid value '' for '--alias <ALIAS>': alias cannot be empty

For more information, try '--help'.
```
