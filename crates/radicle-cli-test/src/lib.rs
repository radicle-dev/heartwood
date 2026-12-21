mod capture;
mod syntax;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync;
use std::{env, fs, io, mem};

use snapbox::cmd::{Command, OutputAssert};
use snapbox::{Assert, IntoData, Redactions};
use thiserror::Error;

const CARGO_TARGET_DIR_DIRNAME: &str = "target";

const CARGO_PROFILE: &str = "debug";

/// Used to ensure the build task is only run once.
static BUILD: sync::Once = sync::Once::new();

#[derive(Error, Debug)]
pub enum Error {
    #[error("parsing failed")]
    Parse,
    #[error("{path}:{line}: {message}")]
    Placeholder {
        path: PathBuf,
        line: usize,
        message: String,
    },
    #[error("invalid pattern {name:?}: {message}")]
    Pattern { name: String, message: String },
    #[error("invalid binding {name:?}: {message}")]
    Binding { name: String, message: String },
    #[error("invalid file path: {0:?}")]
    InvalidFilePath(String),
    #[error("unknown home {0:?}")]
    UnknownHome(String),
    #[error("test file not found: {0:?}")]
    TestNotFound(PathBuf),
    #[error("i/o: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug, PartialEq, Eq)]
enum ExitStatus {
    Success,
    Failure,
}

/// A test which may contain multiple assertions.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Test {
    /// Human-readable context around the test. Functions as documentation.
    context: Vec<String>,
    /// Test assertions to run.
    assertions: Vec<Assertion>,
    /// Whether to check stderr's output instead of stdout.
    stderr: bool,
    /// Whether to expect an error status code.
    fail: bool,
    /// Home directory under which to run this test.
    home: Option<String>,
    /// Local env vars to use just for this test.
    env: HashMap<String, String>,
}

/// An assertion is a command to run with an expected output.
#[derive(Debug, PartialEq, Eq)]
pub struct Assertion {
    /// The test file that contains this assertion.
    path: PathBuf,
    /// Command as written, before tokenization and variable expansion.
    source: String,
    /// Name of command to run, eg. `git`.
    command: String,
    /// Command arguments, eg. `["push"]`.
    args: Vec<String>,
    /// Expected output (stdout or stderr).
    expected: Vec<syntax::Line>,
    /// Expected exit status.
    exit: ExitStatus,
    /// Line number in the test file where this assertion is defined.
    line: usize,
}

impl Assertion {
    fn location(&self) -> String {
        format!("{}:{}", self.path.display(), self.line)
    }

    /// Leave snapshots without named placeholders entirely to Snapbox.
    fn plain_expected(&self) -> Option<String> {
        let mut expected = String::new();
        for line in &self.expected {
            match line.parts.as_slice() {
                [] => {}
                [syntax::Part::Text(text)] => expected.push_str(text),
                _ => return None,
            }
            expected.push('\n');
        }
        Some(expected)
    }
}

#[derive(Debug, Default, PartialEq, Eq, Clone)]
pub struct Home {
    name: Option<String>,
    path: PathBuf,
    envs: HashMap<String, String>,
}

#[derive(Debug)]
pub struct TestRun {
    home: Home,
    env: HashMap<String, String>,
}

impl TestRun {
    fn cd(&mut self, path: PathBuf) {
        self.home.path = path;
    }

    fn envs(&self) -> impl Iterator<Item = (String, String)> + '_ {
        self.home
            .envs
            .iter()
            // Argument expansion and the command must see the same overrides.
            .filter(|(key, _)| !self.env.contains_key(*key))
            .chain(self.env.iter())
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .chain(Some((
                "PWD".to_owned(),
                self.home.path.to_string_lossy().to_string(),
            )))
    }

    fn path(&self) -> PathBuf {
        self.home.path.clone()
    }
}

#[derive(Debug)]
pub struct TestRunner<'a> {
    cwd: Option<PathBuf>,
    homes: HashMap<String, Home>,
    formula: &'a TestFormula,
}

impl<'a> TestRunner<'a> {
    fn new(formula: &'a TestFormula) -> Self {
        Self {
            cwd: None,
            homes: formula.homes.clone(),
            formula,
        }
    }

    fn run(&mut self, test: &'a Test) -> TestRun {
        let mut env = self.formula.env.clone();
        env.extend(test.env.clone());

        if let Some(h) = test.home.as_ref().or(self.formula.default_user.as_ref()) {
            if let Some(home) = self.homes.get(h) {
                env.insert("USER".to_owned(), h.to_owned());
                return TestRun {
                    home: home.clone(),
                    env,
                };
            } else {
                panic!("TestRunner::test: home `~{h}` does not exist");
            }
        }
        TestRun {
            home: Home {
                name: None,
                path: self.cwd.clone().unwrap_or_else(|| self.formula.cwd.clone()),
                envs: HashMap::new(),
            },
            env,
        }
    }

    fn finish(&mut self, run: TestRun) {
        if let Some(name) = &run.home.name {
            self.homes.insert(name.clone(), run.home);
        } else {
            self.cwd = Some(run.home.path);
        }
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct TestFormula {
    /// Current working directory to run the test in.
    cwd: PathBuf,
    /// User homes.
    homes: HashMap<String, Home>,
    /// Registered user to run unnamed blocks as.
    default_user: Option<String>,
    /// Environment to pass to the test.
    env: HashMap<String, String>,
    /// Tests to run.
    tests: Vec<Test>,
    /// Reusable constraints on captured values.
    patterns: capture::Patterns,
    /// Values available before the first command of every run.
    initial: capture::Bindings,
}

impl TestFormula {
    #[must_use]
    pub fn new(cwd: PathBuf) -> Self {
        Self {
            cwd,
            ..Self::default()
        }
    }

    pub fn build(&mut self, binaries: &[(&str, &str)], features: &[&str]) -> &mut Self {
        // We don't need to re-build every time the `build` function is called. Once is enough.
        BUILD.call_once(|| {
            use escargot::format::Message;
            use radicle_log::env_level;
            use radicle_log::test::Logger;
            use radicle_term::Paint;

            Paint::force(true);

            let level = env_level().unwrap_or(log::Level::Debug);
            let logger = Box::new(Logger::new(level));

            log::set_boxed_logger(logger).expect("no other logger should have been set already");
            log::set_max_level(level.to_level_filter());

            for (package, binary) in binaries {
                log::debug!(target: "test", "Building binaries for package `{package}`..");

                let results = escargot::CargoBuild::new()
                    .package(package)
                    .bin(binary)
                    .features(features.join(" "))
                    .manifest_path(cargo_manifest_dir().join("Cargo.toml"))
                    .target_dir(cargo_target_dir())
                    .exec()
                    .unwrap();

                for result in results {
                    match result {
                        Ok(msg) => {
                            if let Ok(Message::CompilerArtifact(a)) = msg.decode()
                                && let Some(e) = a.executable
                            {
                                log::debug!(target: "test", "Built {}", e.display());
                            }
                        }
                        Err(e) => {
                            log::error!(target: "test", "Error building package `{package}`: {e}");
                        }
                    }
                }
            }
        });
        self
    }

    pub fn env(&mut self, key: impl ToString, val: impl ToString) -> &mut Self {
        self.env.insert(key.to_string(), val.to_string());
        self
    }

    /// Run unnamed blocks as this user, sharing the working directory
    /// and environment of blocks explicitly marked with `~user`.
    /// Register the user with [`Self::home`] before running the formula.
    pub fn default_user(&mut self, user: impl ToString) -> &mut Self {
        self.default_user = Some(user.to_string());
        self
    }

    pub fn home(
        &mut self,
        user: impl ToString,
        path: impl AsRef<Path>,
        envs: impl IntoIterator<Item = (impl ToString, impl ToString)>,
    ) -> &mut Self {
        self.homes.insert(
            user.to_string(),
            Home {
                name: Some(user.to_string()),
                path: path.as_ref().to_path_buf(),
                envs: envs
                    .into_iter()
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect(),
            },
        );
        self
    }

    pub fn envs<K: ToString, V: ToString>(
        &mut self,
        envs: impl IntoIterator<Item = (K, V)>,
    ) -> &mut Self {
        for (k, v) in envs {
            self.env.insert(k.to_string(), v.to_string());
        }
        self
    }

    pub fn file(&mut self, path: impl AsRef<Path>) -> Result<&mut Self, Error> {
        let path = path.as_ref();
        let contents = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                return Err(Error::TestNotFound(path.to_path_buf()));
            }
            Err(err) => return Err(err.into()),
        };
        self.read(path, io::Cursor::new(contents))
    }

    pub fn read(&mut self, path: &Path, r: impl io::BufRead) -> Result<&mut Self, Error> {
        let cwd = env::current_dir().ok();
        let path = cwd
            .as_ref()
            .and_then(|dir| path.strip_prefix(dir).ok())
            .unwrap_or(path);
        let mut test = Test::default();
        let mut fenced = false; // Whether we're inside a fenced code block.
        let mut file: Option<(PathBuf, String)> = None; // Path and content of file created by this test block.

        for (row, line) in r.lines().enumerate() {
            let line = line?;

            if line.starts_with("```") {
                if fenced {
                    if let Some((ref path, ref mut content)) = file.take() {
                        // Write file.
                        let path = self.cwd.join(path);

                        if let Some(dir) = path.parent() {
                            log::debug!(target: "test", "Creating directory {}..", dir.display());
                            fs::create_dir_all(dir)?;
                        }
                        log::debug!(target: "test", "Writing {} bytes to {}..", content.len(), path.display());
                        fs::write(path, content)?;
                    } else {
                        // End existing code block.
                        self.tests.push(mem::take(&mut test));
                    }
                } else {
                    for token in line.split_whitespace() {
                        if let Some(home) = token.strip_prefix('~') {
                            test.home = Some(home.to_owned());
                        } else if let Some((key, val)) = token.split_once('=') {
                            test.env.insert(key.to_owned(), val.to_owned());
                        } else if token.contains("stderr") {
                            test.stderr = true;
                        } else if token.contains("fail") {
                            test.fail = true;
                        } else if let Some(path) = token.strip_prefix("./") {
                            file = Some((
                                PathBuf::from_str(path)
                                    .map_err(|_| Error::InvalidFilePath(token.to_owned()))?,
                                String::new(),
                            ));
                        }
                    }
                }
                fenced = !fenced;

                continue;
            }

            if fenced {
                if let Some((_, ref mut content)) = file {
                    content.push_str(line.as_str());
                    content.push('\n');
                } else if let Some(line) = line.strip_prefix('$') {
                    let line = line.trim();

                    let parts = shlex::split(line).ok_or(Error::Parse)?;

                    let (cmd, args) = parts.split_first().ok_or(Error::Parse)?;

                    test.assertions.push(Assertion {
                        path: path.to_path_buf(),
                        source: line.to_owned(),
                        command: cmd.to_owned(),
                        args: args.to_owned(),
                        expected: Vec::new(),
                        exit: if test.fail {
                            ExitStatus::Failure
                        } else {
                            ExitStatus::Success
                        },
                        line: row + 1,
                    });
                } else if let Some(a) = test.assertions.last_mut() {
                    let line = syntax::Line::parse(line).map_err(|message| Error::Placeholder {
                        path: path.to_owned(),
                        line: row + 1,
                        message,
                    })?;
                    a.expected.push(line);
                } else {
                    return Err(Error::Parse);
                }
            } else {
                test.context.push(line);
            }
        }
        Ok(self)
    }

    /// Provide a literal value for `[=name]` in arguments and expected output.
    /// Each run starts with these bindings. A name can only be bound once,
    /// either here or by a capture in the formula.
    #[track_caller]
    pub fn bind(&mut self, name: &str, value: impl ToString) -> Result<&mut Self, Error> {
        self.initial
            .bind(name, value.to_string())
            .map_err(|message| Error::Binding {
                name: name.to_owned(),
                message,
            })?;
        Ok(self)
    }

    /// Register a non-empty, whitespace-free capture such as `[oid=:head]`.
    /// Parsing and formatting the value must reproduce the exact input.
    pub fn word<T: FromStr + ToString + 'static>(
        &mut self,
        name: &str,
    ) -> Result<&mut Self, Error> {
        self.check_pattern_name(name)?;
        self.patterns
            .words
            .insert(name.to_owned(), capture::Word::new::<T>());
        Ok(self)
    }

    /// Register the characters allowed in captures such as `[jj{8}=:change]`.
    /// The alphabets `base16` and `base58btc` are already available.
    pub fn alphabet(&mut self, name: &str, chars: &str) -> Result<&mut Self, Error> {
        self.check_pattern_name(name)?;
        if chars.is_empty() {
            return Err(Error::Pattern {
                name: name.to_owned(),
                message: "expected a non-empty alphabet".into(),
            });
        }
        self.patterns
            .alphabets
            .insert(name.to_owned(), chars.to_owned());
        Ok(self)
    }

    fn check_pattern_name(&self, name: &str) -> Result<(), Error> {
        let message = if !matches!(syntax::identifier(name), Ok((_, ""))) {
            "expected an identifier"
        } else if self.patterns.words.contains_key(name) || self.patterns.alphabet(name).is_some() {
            "already registered"
        } else {
            return Ok(());
        };
        Err(Error::Pattern {
            name: name.to_owned(),
            message: message.into(),
        })
    }

    /// Run the formula and display any failure as a multiline diagnostic.
    #[track_caller]
    pub fn assert(&mut self) {
        if let Err(err) = self.run() {
            panic!("{err}");
        }
    }

    /// Run the formula, returning output mismatches for inspection.
    pub fn run(&mut self) -> Result<bool, io::Error> {
        // Keep Snapbox's wildcards, but treat its default [EXE] placeholder literally.
        let assert = Assert::new()
            .normalize_paths(false)
            .redact_with(Redactions::new());
        let mut runner = TestRunner::new(self);
        let mut bindings = self.initial.clone();

        fs::create_dir_all(&self.cwd)?;

        // For each code block.
        for test in &self.tests {
            let mut run = runner.run(test);

            // For each command.
            for (i, assertion) in test.assertions.iter().enumerate() {
                let location = assertion.location();
                let args = assertion
                    .args
                    .iter()
                    .map(|arg| bindings.argument(arg, &run))
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(|err| bindings.failure(assertion, &location, err, None))?;

                if assertion.command == "cd" {
                    let arg = args.first().ok_or_else(|| {
                        io::Error::other(format!("{location}: missing directory"))
                    })?;
                    let dir: PathBuf = arg.into();
                    let dir = run.path().join(dir);

                    // TODO: Add support for `..` and `/`
                    // TODO: Error if more than one args are given.

                    log::debug!(target: "test", "{location}: `cd {}`..", dir.display());

                    if !dir.exists() {
                        return Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            format!("cd: '{}' does not exist", dir.display()),
                        ));
                    }
                    run.cd(dir);

                    continue;
                }

                if !run.path().exists() {
                    log::warn!(target: "test", "{location}: Directory {} does not exist. Creating..", run.path().display());
                    fs::create_dir_all(run.path())?;
                }

                let jj_envs = if assertion.command == "jj" {
                    vec![
                        ("JJ_RANDOMNESS_SEED", i.to_string()),
                        ("JJ_TIMESTAMP", "2001-02-03T04:05:06+07:00".to_string()),
                        ("JJ_OP_TIMESTAMP", "2001-02-03T04:05:06+07:00".to_string()),
                    ]
                } else {
                    vec![]
                };

                let bins = std::env::join_paths(bins(self.cwd.clone())).unwrap();

                let command = Command::new(assertion.command.clone())
                    .env_clear()
                    .env("PATH", &bins)
                    .env("RUST_BACKTRACE", "1")
                    .envs(jj_envs)
                    .envs(run.envs())
                    .current_dir(run.path())
                    .args(args.clone())
                    .with_assert(assert.clone());

                // On Windows, inherit `SystemRoot`.
                #[cfg(windows)]
                let command = command
                    .envs(env::vars().filter(|(key, _)| key.eq_ignore_ascii_case("SystemRoot")));

                log::debug!(target: "test", "{location}: `{} {}` @ {}", assertion.command, args.join(" "), run.path().display());
                log::trace!(target: "test", "{location}: {}", run.envs().map(|(k, v)| format!("{}={}", k, v)).collect::<Vec<_>>().join(", "));
                log::logger().flush();

                // Even though it would be possible to use `Command::assert` to directly obtain
                // `OutputAssert`, we use `Command::output` to be able to handle `io::ErrorKind::NotFound`
                // separately and provide a more helpful error message in that case.
                match command.output() {
                    Ok(output) => {
                        #[cfg(windows)]
                        let output = {
                            let mut output = output;
                            normalize_windows_paths(&mut output.stdout);
                            normalize_windows_paths(&mut output.stderr);
                            output
                        };
                        let (stream, actual) = if test.stderr {
                            ("stderr", output.stderr.as_slice())
                        } else {
                            ("stdout", output.stdout.as_slice())
                        };
                        let pending = if let Some(expected) = assertion.plain_expected() {
                            assert
                                .try_eq(Some(&stream), actual.into_data(), expected.into_data())
                                .map_err(|diff| {
                                    bindings.failure(
                                        assertion,
                                        &location,
                                        "output mismatch",
                                        Some(diff),
                                    )
                                })?;
                            None
                        } else {
                            Some(bindings.check(
                                assertion,
                                actual,
                                stream,
                                &assert,
                                &self.patterns,
                            )?)
                        };
                        let matches = OutputAssert::new(output).with_assert(assert.clone());
                        match assertion.exit {
                            ExitStatus::Success => {
                                matches.success();
                            }
                            ExitStatus::Failure => {
                                matches.failure();
                            }
                        }
                        if let Some(pending) = pending {
                            bindings = pending;
                        }
                    }
                    Err(err) => {
                        if err.kind() == io::ErrorKind::NotFound {
                            log::error!(target: "test", "{location}: Command `{}` does not exist..", assertion.command);
                        }
                        return Err(io::Error::new(
                            err.kind(),
                            format!("{location}: {err}: `{}`", assertion.command),
                        ));
                    }
                }
            }
            runner.finish(run);
        }
        Ok(true)
    }
}

/// Normalize drive-qualified Windows paths, compressing sequences of backslashes
/// to a forward slash.
#[cfg(windows)]
fn normalize_windows_paths(bytes: &mut Vec<u8>) {
    let mut path = false;
    let mut i = 0;
    let mut len = 0;
    while i < bytes.len() {
        // Detect drive-qualified paths, e.g., `C:\` or `D:\`.
        if bytes[i].is_ascii_alphabetic()
            && bytes.get(i + 1) == Some(&b':')
            && bytes.get(i + 2) == Some(&b'\\')
        {
            path = true;
        }

        match bytes[i] {
            b'\n' | b'\r' | b'"' | b'\'' => path = false,
            b'\\' if path => {
                i += match bytes.get(i + 1) {
                    Some(b'\\') => {
                        // Repeated backslash, common in escaped Rust debug
                        // output, e.g., `"C:\\Users\\example"`.
                        2
                    }
                    _ => 1,
                };
                bytes[len] = b'/';
                len += 1;

                continue;
            }
            _ => {}
        }

        bytes[len] = bytes[i];
        len += 1;
        i += 1;
    }

    bytes.truncate(len);
}

fn cargo_manifest_dir() -> PathBuf {
    env::var("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap()
}

fn cargo_target_dir() -> PathBuf {
    env::var("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or(cargo_manifest_dir().join(CARGO_TARGET_DIR_DIRNAME))
}

/// Get the list of binary paths to use as `$PATH` for the tests,
/// starting with the current working directory.
fn bins(cwd: PathBuf) -> Vec<PathBuf> {
    let mut bins: Vec<PathBuf> = Vec::new();

    // Add current working directory to `$PATH`,
    // this makes it more convenient to execute scripts during testing.
    bins.push(cwd);

    bins.push(cargo_target_dir().join(CARGO_PROFILE));

    // Add the "real" `$PATH`.
    if let Ok(path) = env::var("PATH") {
        bins.extend(env::split_paths(&path));
    }

    #[cfg(windows)]
    {
        // Radicle CLI tests rely on various Unix coreutils
        // (such as `ls` and `touch`) being available.
        // On Windows, it is very likely that we can find them in the
        // following location.
        // Note that adding this path to the end of `$PATH` causes
        // no harm, even if the directory does not exist.
        bins.push(PathBuf::from(r#"C:\Program Files\Git\usr\bin"#));
    }

    bins
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_user_shares_state_with_named_blocks() {
        let mut formula = TestFormula::new("root".into());
        formula
            .home("alice", "alice", [("COLOR", "blue")])
            .home("bob", "bob", [("COLOR", "green")])
            .default_user("alice");

        let unnamed = Test::default();
        let alice = Test {
            home: Some("alice".into()),
            env: HashMap::from([("COLOR".into(), "red".into())]),
            ..Test::default()
        };
        let bob = Test {
            home: Some("bob".into()),
            ..Test::default()
        };
        let mut runner = TestRunner::new(&formula);
        let mut run = runner.run(&unnamed);
        let env = run.envs().collect::<HashMap<_, _>>();
        assert_eq!(env.get("USER").map(String::as_str), Some("alice"));
        assert_eq!(env.get("COLOR").map(String::as_str), Some("blue"));
        run.cd(run.path().join("src"));
        runner.finish(run);

        let run = runner.run(&bob);
        let env = run.envs().collect::<HashMap<_, _>>();
        assert_eq!(env.get("USER").map(String::as_str), Some("bob"));
        assert_eq!(env.get("COLOR").map(String::as_str), Some("green"));
        assert_eq!(run.path(), Path::new("bob"));
        runner.finish(run);

        let run = runner.run(&alice);
        assert_eq!(run.path(), Path::new("alice/src"));
        assert_eq!(run.envs().find(|(k, _)| k == "COLOR").unwrap().1, "red");
        runner.finish(run);

        let run = runner.run(&unnamed);
        assert_eq!(run.path(), Path::new("alice/src"));
        assert_eq!(run.envs().find(|(k, _)| k == "COLOR").unwrap().1, "blue");
    }

    #[test]
    fn parse() {
        let input = r#"
Let's try to track @dave and @sean:
``` RAD_HINT=true
$ rad track @dave
Tracking relationship established for @dave.
Nothing to do.

$ rad track @sean
Tracking relationship established for @sean.
Nothing to do.
```
Super, now let's move on to the next step.
``` ~alice (stderr)
$ rad sync
```
"#
        .trim()
        .as_bytes()
        .to_owned();

        let cwd = PathBuf::from("radicle-cli-test");

        let mut actual = TestFormula::new(cwd.clone());
        let path = Path::new("test.md").to_path_buf();
        actual
            .read(path.as_path(), io::BufReader::new(io::Cursor::new(input)))
            .unwrap();

        let expected = TestFormula {
            default_user: None,
            homes: HashMap::new(),
            cwd: cwd.clone(),
            env: HashMap::new(),
            patterns: capture::Patterns::default(),
            initial: capture::Bindings::default(),
            tests: vec![
                Test {
                    context: vec![String::from("Let's try to track @dave and @sean:")],
                    home: None,
                    assertions: vec![
                        Assertion {
                            line: 3,
                            source: "rad track @dave".into(),
                            path: path.clone(),
                            command: String::from("rad"),
                            args: vec![String::from("track"), String::from("@dave")],
                            expected: vec![
                                syntax::Line::parse(
                                    "Tracking relationship established for @dave.".into(),
                                )
                                .unwrap(),
                                syntax::Line::parse("Nothing to do.".into()).unwrap(),
                                syntax::Line::parse(String::new()).unwrap(),
                            ],
                            exit: ExitStatus::Success,
                        },
                        Assertion {
                            line: 7,
                            source: "rad track @sean".into(),
                            path: path.clone(),
                            command: String::from("rad"),
                            args: vec![String::from("track"), String::from("@sean")],
                            expected: vec![
                                syntax::Line::parse(
                                    "Tracking relationship established for @sean.".into(),
                                )
                                .unwrap(),
                                syntax::Line::parse("Nothing to do.".into()).unwrap(),
                            ],
                            exit: ExitStatus::Success,
                        },
                    ],
                    fail: false,
                    stderr: false,
                    env: vec![("RAD_HINT".to_owned(), "true".to_owned())]
                        .into_iter()
                        .collect(),
                },
                Test {
                    context: vec![String::from("Super, now let's move on to the next step.")],
                    home: Some("alice".to_owned()),
                    assertions: vec![Assertion {
                        line: 13,
                        source: "rad sync".into(),
                        path: path.clone(),
                        command: String::from("rad"),
                        args: vec![String::from("sync")],
                        expected: Vec::new(),
                        exit: ExitStatus::Success,
                    }],
                    fail: false,
                    stderr: true,
                    env: HashMap::default(),
                },
            ],
        };

        assert_eq!(actual, expected);
    }

    #[test]
    fn run() {
        let input = r#"
Running a simple command such as `head`:
```
$ head -n 2 Cargo.toml
[package]
name = "radicle-cli-test"
```
"#
        .trim()
        .as_bytes()
        .to_owned();

        let mut formula = TestFormula::new(PathBuf::from_str(env!("CARGO_MANIFEST_DIR")).unwrap());
        formula
            .read(
                Path::new("test.md"),
                io::BufReader::new(io::Cursor::new(input)),
            )
            .unwrap();
        formula.assert();
    }

    #[test]
    fn example_spaced_brackets() {
        let input = r#"
Running a simple command such as `head`:
```
$ echo "    hello"
[..]hello
$ echo "    hello"
[..  ]hello
$ echo "    hello"
[  ..]hello
$ echo "[bug, good-first-issue]"
[bug, good-first-issue]
$ echo "[bug, good-first-issue]"
[bug, [  ..    ]-issue]
$ echo "[bug, good-first-issue]"
[bug, [  ...   ]-issue]
```
"#
        .trim()
        .as_bytes()
        .to_owned();

        let mut formula = TestFormula::new(PathBuf::from_str(env!("CARGO_MANIFEST_DIR")).unwrap());
        formula
            .read(
                Path::new("test.md"),
                io::BufReader::new(io::Cursor::new(input)),
            )
            .unwrap();
        formula.assert();
    }
}
