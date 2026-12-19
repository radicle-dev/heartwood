# radicle-cli-test

Test your CLI with the help of markdown descriptions.

## Example

Test flows are described in markdown like this example:

````` markdown
# Echoing works

When I call echo, it answers:

```
$ echo "ohai"
ohai
```
`````

Say this is placed in `kind-echo.md`, this is what the corresponding test case
would look like:

``` rust
use std::path::Path;
use radicle_cli_test::TestFormula;

#[test]
fn kind_echo() {
    TestFormula::new(std::env::current_dir().unwrap())
        .file(Path::new("./kind-echo.md"))
        .unwrap()
        .assert();
}
```

Use `assert()` to display a failure at the call site, or `run()` to inspect
the returned error. Output mismatches show the command as written and
expand known references in the expected output. The diff is followed by
the available bindings in name order, with their values and definition
locations. Undefined references in command arguments also show this list.

## Captures and references

When the value of an identifier can change, capture it where it first appears
and refer to it in later commands and output. For example, check that Git
prints the first seven characters of the same commit ID in both forms.

```
$ git rev-parse HEAD
[base16{40} ≕ head]
$ git rev-parse --short=7 [=head]
[=head:7]
```

A definition reads from left to right. In `[oid ≕ head]`, `oid` is the
pattern and `head` is the name given to the matching text. You can write
`=:` for `≕` and omit the spaces, as in `[oid=:head]`. Refer to that value
with `[=head]`.

| Placeholder | Meaning |
| --- | --- |
| `[..]` or `[..     ]` | Match any number of characters on one line, including none. |
| `[=:id]` or `[..=:id]` | Bind non-empty text on one line to `id`. |
| `["abc123"=:id]` | Require the literal text `abc123` and bind it to `id`. |
| `[oid=:id]` | Parse a word with the type registered as `oid` and check its spelling. |
| `[base16{7}=:id]` | Bind exactly seven lowercase hexadecimal digits. |
| `[base58btc{87,88}=:sig]` | Bind 87 or 88 characters from the Base58btc alphabet. |
| `[=id]` | Require the exact value of `id`, or insert it into an argument. |
| `[=id:7]` | Use the first seven Unicode characters of `id`. |

Spaces just inside the brackets are padding, as in `[ .. ≕ id   ]` and
`[=id       ]`. Spaces outside the brackets count. A line containing only
`...` still matches zero or more complete lines. Ordinary brackets such as
`[package]` are literal.

Names start with an ASCII letter or underscore and may also contain digits.
Each name can be bound once per call to `TestFormula::run`. Different names
can have the same value. A reference can use an earlier capture in the same
line or assertion. An undefined name, a duplicate binding, or a prefix length
outside the range from one to the number of characters is an error.

```
$ echo 'red red'
[≕color] [=color]
$ echo "car=[=color]"
car=[=color]
```

Captures become available to later commands once both the selected stream
(stdout or stderr) and the exit status match. They span code blocks, working
directories, users and all files loaded into the same run. Each run starts
with only the initial bindings supplied by Rust.

Arguments are split with `shlex` before references are expanded. Quote an
argument if its placeholder includes padding. A bound value stays in one
argument even if it contains spaces. Only the original argument text undergoes
environment expansion. Bound text is always literal, including `$HOME`,
`[..]` and other placeholder syntax. References apply to command arguments
(including `cd`) and expected output. File creation blocks are written verbatim
when the Markdown is read.

### Initial bindings

When the test already knows a value, use `TestFormula::bind` to make it
available from the first command. For example, `formula.bind("repo", rid)?`
lets the Markdown use `[=repo]` in both the command and its output.

```
$ rad seed [=repo] --no-fetch
✓ Seeding policy updated for [=repo] with scope 'followed'
```

Heartwood's CLI test environment binds each profile's node ID under its
alias. For example, `[=alice]` refers to Alice's node ID even in a `~bob`
block. A test that creates Alice's profile with `rad auth` can capture the
new ID from that command's output instead.

### Words and alphabets

Register a Rust type or a set of characters before calling `run`.

```rust
use radicle_cli_test::TestFormula;

let mut formula = TestFormula::new(std::env::current_dir()?);
formula
    .word::<u32>("number")?
    .alphabet("jj", "klmnopqrstuvwxyz")?;
# Ok::<(), Box<dyn std::error::Error>>(())
```

A word is non-empty and contains no whitespace. The registered type must
implement `FromStr` and `ToString`. Parsing the captured text and formatting
the result must reproduce the exact text. For example, `[number=:n]` accepts
`42` and rejects `042`. Words can appear next to punctuation, as in
`[number=:start]..[number=:end]`.

An alphabet requires a length in Unicode characters. Use `{n}` for an exact
length or `{min,max}` for an inclusive range. Both bounds must be positive.
The built-in alphabets are `base16` (`0-9` and `a-f`) and `base58btc` (ASCII
letters and digits except `0`, `O`, `I` and `l`). A multibase prefix can be
written separately, as in `z[base58btc{87,88}=:sig]`. The example above also
allows `[jj{8}=:change]` for an abbreviated Jujutsu change ID.

Word and alphabet names share a namespace local to the formula. Registering
the same name twice is an error. Heartwood registers `oid` for Git object
IDs, `rid` for repository IDs with the `rad:` prefix, `rid_key` for their bare
keys, and `nid` for node IDs.

### Matching rules

- Captures see UTF-8 output after newline and platform path normalization.
- Literal constraints use `\"` to quote a double quote and
  `\\` for a backslash. A quoted literal can contain brackets
  or be empty.
- A capture never spans lines. When several splits are possible, the shortest
  value that lets the rest of the line match wins. Separate adjacent
  unconstrained captures, including an unconstrained capture next to `[..]`,
  with literal text or constrain one of them.
- After `...`, matching resumes on the first line that matches the next
  expectation. Later lines never cause an earlier line to be reconsidered.
  Use specific delimiters or fixed-width patterns for ambiguous output.
