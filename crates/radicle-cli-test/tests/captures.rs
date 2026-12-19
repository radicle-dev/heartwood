use std::path::Path;

use radicle_cli_test::TestFormula;

fn formula() -> TestFormula {
    TestFormula::new(env!("CARGO_MANIFEST_DIR").into())
}

#[test]
fn initial_bindings_are_literal_and_shared_across_users() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut test = formula();
    test.home("alice", root, [("COLOR", "blue")])
        .home("bob", root, [("COLOR", "red")])
        .read(
            Path::new("initial.md"),
            br#"``` ~alice
$ printf '<%s>\n' [=bob]
<[=bob]>
$ echo [=bob:3] [=number]
Bob [=:copy]
```
``` ~bob
$ echo [=copy] [=bob]
[=number] [=bob]
```
"#
            .as_slice(),
        )
        .unwrap()
        .bind("bob", "Bob $COLOR [=unknown] [..]")
        .unwrap()
        .bind("number", 42)
        .unwrap();
    assert!(test.bind("bob", "other").is_err());
    assert!(test.bind("bad name", "x").is_err());
    test.assert();
    test.assert();
}

#[test]
fn capture_cannot_rebind_an_initial_value() {
    let mut test = formula();
    test.bind("id", "abc")
        .unwrap()
        .read(
            Path::new("duplicate.md"),
            b"```\n$ echo abc\n[=:id]\n```".as_slice(),
        )
        .unwrap();
    let err = test.run().unwrap_err().to_string();
    for detail in ["duplicate.md:3", "duplicate binding id", "captures.rs:"] {
        assert!(err.contains(detail), "{err}");
    }
}

#[test]
fn across_files_users_directories_and_runs() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut test = formula();
    test.home("alice", root, [("COLOR", "blue")])
        .home("bob", root, [("COLOR", "red")])
        .read(
            Path::new("one.md"),
            br#"``` ~alice
$ echo src
[=:dir]
$ cd [=dir]
$ echo "$COLOR sky"
[ .. =: color   ] sky
```
"#
            .as_slice(),
        )
        .unwrap()
        .read(
            Path::new("two.md"),
            br#"``` ~bob (stderr) (fail)
$ sh -c 'echo "$COLOR" >&2; exit 1'
["red"=:other]
```
``` ~alice
$ echo $COLOR-[=other]-[=color:2]
[=color]-[=other]-bl
$ ls lib.rs
lib.rs
```
"#
            .as_slice(),
        )
        .unwrap();
    test.assert();
    test.assert();
}

#[test]
fn literal_argument_and_output() {
    // The value must remain a single argument. printf repeats its format for extra arguments.
    let mut test = formula();
    test.env("VAR", "expanded")
        .env("MARKER", "[=unknown]")
        .read(
            Path::new("literal.md"),
            br#"```
$ printf 'a b $%s %s [..] .*\n' VAR "$MARKER"
[=:value]
$ printf '<%s>\n' $VAR-[=value]
<expanded-[=value]>
```
"#
            .as_slice(),
        )
        .unwrap();
    test.assert();
}

#[test]
fn brackets_are_literal_with_and_without_captures() {
    let mut test = formula();
    test.read(
        Path::new("brackets.md"),
        br#"```
$ echo 'run tool[EXE]'
[..] tool[EXE]
$ echo 'run tool[EXE]'
[=:action] tool[EXE]
```
"#
        .as_slice(),
    )
    .unwrap();
    test.assert();
}

#[test]
fn mixed_snapshot() {
    let mut test = formula();
    test.read(
        Path::new("mixed.md"),
        r#"```
$ printf '%s\n' skip 'no match' 'foo ab12 = ab12 ...' 'é🦀! é🦀 é🦀!' 'a.[]+ a.[]+' skip
...
[  ... ] [base16{4} ≕ id   ] = [=id  ] [..]
[≕word] [=word:2] ["é🦀!" ≕ same]
["a.[]+"=:literal] [=literal]
...
$ echo [=same] [=id:2]
[=word] ab
$ echo [=word] [=id]
[..≕copy] [=id]
$ echo 'a=:b≕c a=:b≕c'
["a=:b≕c"=:operators] [=operators]
$ echo [=operators]
["a=:b≕c" ≕ matched]
```
"#
        .as_bytes(),
    )
    .unwrap();
    test.assert();
}

#[test]
fn mismatch_expands_references_and_lists_all_bindings() {
    let mut test = formula();
    test.bind("z", "unused")
        .unwrap()
        .read(
            &std::env::current_dir().unwrap().join("first.md"),
            "```\n$ echo é🦀abc\n[=:id]\n```\n".as_bytes(),
        )
        .unwrap()
        .read(
            Path::new("second.md"),
            "```\n$ echo 'other value'\n[ =id:2  ] [=id]\n```\n".as_bytes(),
        )
        .unwrap();
    let err = test.run().unwrap_err().to_string();
    let (diff, bindings) = err.split_once("\n\nBindings\n").unwrap();
    assert!(
        diff.starts_with(
            "second.md:3: expected the first 2 characters of id\n\n  $ echo 'other value'\n"
        ),
        "{err}"
    );
    assert!(
        diff.contains("é🦀") && diff.contains("é🦀abc") && diff.contains("other"),
        "{err}"
    );
    assert!(
        !diff.contains("[=id]") && !diff.contains("[ =id:2"),
        "{err}"
    );
    assert!(
        bindings.starts_with("  id = \"é🦀abc\"  (first.md:3)\n  z = \"unused\"  ("),
        "{err}"
    );
    assert!(bindings.contains("captures.rs:"), "{err}");
}

#[test]
fn unknown_references_and_plain_mismatches_show_available_bindings() {
    for input in [
        "$ echo [=idd]\n",
        "$ echo xyz\n[=idd]\n",
        "$ echo xyz\nabc\n",
    ] {
        let mut test = formula();
        test.read(
            Path::new("typo.md"),
            format!("```\n$ echo abc\n[=:id]\n{input}```").as_bytes(),
        )
        .unwrap();
        let err = test.run().unwrap_err().to_string();
        assert!(
            err.contains("Bindings\n  id = \"abc\"  (typo.md:3)"),
            "{err}"
        );
        if input.contains("idd") {
            assert!(err.contains("undefined reference idd"), "{err}");
        }
    }
}

#[test]
#[should_panic(expected = "same.md:3: expected id\n\n  $ echo abc xyz\n")]
fn assertion_displays_multiline_failure() {
    formula()
        .read(
            Path::new("same.md"),
            b"```\n$ echo abc xyz\n[base16{3}=:id] [=id]\n```".as_slice(),
        )
        .unwrap()
        .assert();
}

#[test]
fn invalid_snapshots() {
    for (input, message) in [
        ("$ echo a\n[=:id]\n$ echo b\n[=:id]", "duplicate binding id"),
        ("$ echo 'a a'\n[=:x] [=:x]", "duplicate binding x"),
        ("$ echo a\n[=missing]", "undefined reference missing"),
        ("$ echo 'ab'\n[=:x]\n$ echo abc\n[=x]", "expected x"),
        ("$ echo [=missing]", "undefined reference missing"),
        ("$ echo a\n[=:x]\n$ echo [=x:2]", "prefix length 2"),
        ("$ echo a\n[=:x]\n$ echo a\n[=x:2]", "prefix length 2"),
        ("$ echo a\n[unknown=:x]", "unknown word unknown"),
        ("$ echo\n[=:x]", "output mismatch"),
        ("$ echo\n[..≕x]", "output mismatch"),
        ("$ echo 'abc!'\n[base16{3}=:x]", "output mismatch"),
        ("$ echo 'aX'\n[\"a.\"=:x]", "output mismatch"),
        ("$ echo 'a b'\n[=:x]  b", "output mismatch"),
        ("$ echo '[..]'\n[=:x]\n$ echo any\n[=x]", "expected x"),
        ("$ echo 'a b'\n[=:x] [=x]", "expected x"),
        ("$ echo x\n[missing{1}≕x]", "unknown alphabet missing"),
        ("$ echo x\n[base16{2,1}≕x]", "invalid length"),
        ("$ echo FF\n[base16{2}≕x]", "output mismatch"),
        ("$ echo 0\n[base58btc{1}≕x]", "output mismatch"),
        ("$ echo O\n[base58btc{1}≕x]", "output mismatch"),
        ("$ echo a\n[base16{2,3}=:x]", "output mismatch"),
        ("$ echo abcd\n[base16{2,3}=:x]", "output mismatch"),
        ("$ echo x\n[=:x][..≕y]", "adjacent unconstrained"),
        ("$ echo x\n[ .. ][=:x]", "needs a separator"),
        ("$ echo x\n[=id:0]", "invalid prefix length"),
        ("$ echo [=x:bad]", "invalid prefix length"),
    ] {
        let mut test = formula();
        let err = match test.read(
            Path::new("failure.md"),
            format!("```\n{input}\n```\n").as_bytes(),
        ) {
            Ok(test) => test.run().unwrap_err().to_string(),
            Err(err) => err.to_string(),
        };
        assert!(
            err.contains("failure.md:") && err.contains(message),
            "{input}: {err}"
        );
    }
}

#[test]
fn file_contents_are_verbatim() {
    let dir = tempfile::tempdir().unwrap();
    let mut test = TestFormula::new(dir.path().into());
    test.read(
        Path::new("files.md"),
        br#"``` ./sample
[=unbound] [=:invalid
```
```
$ cat sample
[=:content]
$ echo [=content]
[=content]
```
"#
        .as_slice(),
    )
    .unwrap();
    test.assert();
}

#[test]
fn words_are_canonical_and_local_to_the_formula() {
    let source = "```\n$ echo 12..34/5\n[num=:a]..[num ≕ b]/[num=:c]\n$ echo [=b][=a]\n3412\n```";
    let mut test = formula();
    test.read(Path::new("numbers.md"), source.as_bytes())
        .unwrap()
        .word::<u8>("num")
        .unwrap();
    assert!(test.word::<u16>("num").is_err());
    assert!(test.word::<u8>("bad name").is_err());
    assert!(test.alphabet("num", "012").is_err());
    test.assert();

    let mut other = formula();
    other
        .read(Path::new("numbers.md"), source.as_bytes())
        .unwrap();
    let err = other.run().unwrap_err().to_string();
    assert!(err.contains("numbers.md:3: unknown word num"), "{err}");

    for (input, word) in [("01", "num"), ("256", "num"), ("a b", "text"), ("", "text")] {
        let mut test = formula();
        test.word::<u8>("num")
            .unwrap()
            .word::<String>("text")
            .unwrap()
            .read(
                Path::new("word.md"),
                format!("```\n$ echo '{input}'\n[{word}=:x]\n```").as_bytes(),
            )
            .unwrap();
        assert!(test.run().is_err(), "{input}");
    }
}

#[test]
fn alphabets_count_characters_and_backtrack() {
    let mut test = formula();
    test.alphabet("icons", "é🦀").unwrap();
    assert!(test.alphabet("icons", "x").is_err());
    assert!(test.word::<String>("icons").is_err());
    assert!(test.alphabet("base16", "abc").is_err());
    assert!(test.word::<String>("base58btc").is_err());
    assert!(test.alphabet("bad name", "a").is_err());
    assert!(test.alphabet("empty", "").is_err());
    test.read(
        Path::new("alphabets.md"),
        "```
$ echo é🦀1Az/abc123
[icons{2}=:i][base58btc{2,3}=:s]/[base16{1,4}=:a]123
$ echo [=i:1] [=s] [=a]
é 1Az abc
```"
        .as_bytes(),
    )
    .unwrap();
    test.assert();
}
