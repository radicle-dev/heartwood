//! Run-local bindings and matching of snapshots containing placeholders.

use std::any::TypeId;
use std::collections::{BTreeMap, HashMap};
use std::fmt::{self, Write as _};
use std::io;
use std::str::FromStr;

use snapbox::filter::{NormalizeToExpected, normalize_lines};
use snapbox::{Assert, IntoData};

use super::syntax::{self, Constraint, Part};
use super::{Assertion, TestRun};

#[derive(Debug)]
pub(super) struct Word {
    ty: TypeId,
    accepts: fn(&str) -> bool,
}

impl Word {
    pub fn new<T: FromStr + ToString + 'static>() -> Self {
        Self {
            ty: TypeId::of::<T>(),
            accepts: |value| {
                value
                    .parse::<T>()
                    .is_ok_and(|word| word.to_string() == value)
            },
        }
    }
}

// Compare the registered types, since function addresses are not unique.
impl PartialEq for Word {
    fn eq(&self, other: &Self) -> bool {
        self.ty == other.ty
    }
}

impl Eq for Word {}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Patterns {
    pub words: HashMap<String, Word>,
    pub alphabets: HashMap<String, String>,
}

impl Patterns {
    pub fn alphabet(&self, name: &str) -> Option<&str> {
        match name {
            "base16" => Some("0123456789abcdef"),
            "base58btc" => Some("123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"),
            _ => self.alphabets.get(name).map(String::as_str),
        }
    }

    /// Consider only prefixes allowed by this constraint, shortest first.
    fn matches(
        &self,
        constraint: &Constraint,
        actual: &str,
        last: bool,
        mut try_match: impl FnMut(&str, &str) -> bool,
    ) -> bool {
        match constraint {
            Constraint::Any => splits(actual, last)
                .any(|(value, tail)| !value.is_empty() && try_match(value, tail)),
            Constraint::Literal(literal) => actual
                .strip_prefix(literal)
                .is_some_and(|tail| try_match(literal, tail)),
            Constraint::Word(key) => {
                let Some(word) = self.words.get(key) else {
                    return false;
                };
                let end = actual.find(char::is_whitespace).unwrap_or(actual.len());
                splits(actual, last)
                    .take_while(|(value, _)| value.len() <= end)
                    .any(|(value, tail)| {
                        !value.is_empty() && (word.accepts)(value) && try_match(value, tail)
                    })
            }
            Constraint::Alphabet(key, length) => {
                let Some(alphabet) = self.alphabet(key) else {
                    return false;
                };
                let mut chars = actual.chars();
                for n in 1..=*length.end() {
                    let Some(c) = chars.next() else { break };
                    if !alphabet.contains(c) {
                        break;
                    }
                    if n >= *length.start() {
                        let tail = chars.as_str();
                        let (value, _) = actual.split_at(actual.len() - tail.len());
                        if try_match(value, tail) {
                            return true;
                        }
                    }
                }
                false
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Bindings(BTreeMap<String, Binding>);

#[derive(Clone, Debug, PartialEq, Eq)]
struct Binding {
    value: String,
    location: String,
}

impl Bindings {
    #[track_caller]
    pub fn bind(&mut self, name: &str, value: String) -> Result<(), String> {
        if !matches!(syntax::identifier(name), Ok((_, ""))) {
            return Err("expected an identifier".into());
        }
        self.ensure_unbound(name)?;
        self.0.insert(
            name.to_owned(),
            Binding {
                value,
                location: std::panic::Location::caller().to_string(),
            },
        );
        Ok(())
    }

    fn ensure_unbound(&self, name: &str) -> Result<(), String> {
        if let Some(previous) = self.0.get(name) {
            return Err(format!(
                "duplicate binding {name}, first bound at {}",
                previous.location
            ));
        }
        Ok(())
    }

    fn reference(&self, name: &str, prefix: Option<usize>) -> Result<&str, String> {
        let binding = self
            .0
            .get(name)
            .ok_or_else(|| format!("undefined reference {name}"))?;
        let Some(len) = prefix else {
            return Ok(&binding.value);
        };
        let (index, c) = binding
            .value
            .char_indices()
            .nth(len - 1)
            .ok_or_else(|| format!("prefix length {len} exceeds the length of {name}"))?;
        Ok(binding.value.split_at(index + c.len_utf8()).0)
    }

    pub fn argument(&self, arg: &str, run: &TestRun) -> Result<String, String> {
        let mut expanded = String::new();
        for part in syntax::parse(arg, false)? {
            match part {
                Part::Text(mut text) => {
                    for (key, value) in run.envs() {
                        text = text.replace(&format!("${key}"), &value);
                    }
                    expanded.push_str(&text);
                }
                Part::Reference(name, prefix, _) => {
                    expanded.push_str(self.reference(&name, prefix)?)
                }
                Part::Capture(..) => unreachable!("arguments only contain references"),
            }
        }
        Ok(expanded)
    }

    /// Expand only parsed references. Work backwards so earlier spans stay
    /// valid even when a value changes the length of the line.
    fn expected(&self, line: &syntax::Line) -> String {
        let mut expected = line.source.clone();
        for part in line.parts.iter().rev() {
            if let Part::Reference(name, prefix, span) = part
                && let Ok(value) = self.reference(name, *prefix)
            {
                expected.replace_range(span.clone(), value);
            }
        }
        expected.push('\n');
        expected
    }

    pub fn failure(
        &self,
        assertion: &Assertion,
        location: &str,
        reason: impl fmt::Display,
        diff: Option<snapbox::assert::Error>,
    ) -> io::Error {
        let mut message = format!("{location}: {reason}\n\n  $ {}", assertion.source);
        if let Some(diff) = diff {
            write!(message, "\n\n{}", diff.to_string().trim()).unwrap();
        }
        if !self.0.is_empty() {
            message.push_str("\n\nBindings");
            for (name, binding) in &self.0 {
                write!(
                    message,
                    "\n  {name} = {:?}  ({})",
                    binding.value, binding.location
                )
                .unwrap();
            }
        }
        io::Error::other(message)
    }

    /// Keep tentative values private until all output and the exit status agree.
    pub fn check(
        &self,
        assertion: &Assertion,
        actual: &[u8],
        stream: &str,
        assert: &Assert,
        patterns: &Patterns,
    ) -> io::Result<Self> {
        let actual = std::str::from_utf8(actual).map_err(|err| {
            self.failure(
                assertion,
                &assertion.location(),
                format_args!("{stream}: {err}"),
                None,
            )
        })?;
        let actual = normalize_lines(actual);
        let mut lines = actual.split_inclusive('\n');
        let mut pending = self.clone();
        let mut elide = false;

        for (index, line) in assertion.expected.iter().enumerate() {
            if line.source == "..." {
                elide = true;
                continue;
            }
            let location = format!(
                "{}:{}",
                assertion.path.display(),
                assertion.line + index + 1
            );
            for part in &line.parts {
                match part {
                    Part::Capture(_, Constraint::Word(name))
                        if !patterns.words.contains_key(name) =>
                    {
                        return Err(pending.failure(
                            assertion,
                            &location,
                            format_args!("unknown word {name}"),
                            None,
                        ));
                    }
                    Part::Capture(_, Constraint::Alphabet(name, _))
                        if patterns.alphabet(name).is_none() =>
                    {
                        return Err(pending.failure(
                            assertion,
                            &location,
                            format_args!("unknown alphabet {name}"),
                            None,
                        ));
                    }
                    Part::Text(_) | Part::Capture(..) | Part::Reference(..) => {}
                }
            }
            // Like Snapbox, resume after an elision at the first matching line.
            loop {
                let mut matcher = Matcher {
                    patterns,
                    bindings: &mut pending,
                    location: &location,
                    error: None,
                };
                let next = lines.next();
                if let Some(text) = next.and_then(|s| s.strip_suffix('\n'))
                    && matcher.matches(&line.parts, text)
                {
                    break;
                }
                if !elide || lines.clone().next().is_none() {
                    let (reason, bindings) = match &matcher.error {
                        Some(err) => (err.reason.as_str(), &err.bindings),
                        None => ("output mismatch", &*matcher.bindings),
                    };
                    let diff = assert
                        .try_eq(
                            Some(&stream),
                            next.unwrap_or_default().into_data(),
                            bindings.expected(line).raw(),
                        )
                        .err();
                    return Err(bindings.failure(assertion, &location, reason, diff));
                }
            }
            elide = false;
        }
        if !elide && let Some(extra) = lines.next() {
            return Err(pending.failure(
                assertion,
                &assertion.location(),
                format_args!("unexpected {stream} line {extra:?}"),
                None,
            ));
        }
        Ok(pending)
    }
}

struct Matcher<'a> {
    bindings: &'a mut Bindings,
    location: &'a str,
    patterns: &'a Patterns,
    error: Option<Mismatch>,
}

struct Mismatch {
    remaining: usize,
    reason: String,
    bindings: Bindings,
}

impl Matcher<'_> {
    /// Preserve the bindings at the furthest failed reference before
    /// backtracking removes captures made earlier on the same line.
    fn fail(&mut self, remaining: usize, reason: String) -> bool {
        if self
            .error
            .as_ref()
            .is_none_or(|best| remaining < best.remaining)
        {
            self.error = Some(Mismatch {
                remaining,
                reason,
                bindings: self.bindings.clone(),
            });
        }
        false
    }

    /// Try the shortest split that satisfies the rest of this line. References
    /// compare strings directly, even when the value contains Snapbox syntax.
    fn matches(&mut self, parts: &[Part], actual: &str) -> bool {
        let Some((part, rest)) = parts.split_first() else {
            return actual.is_empty();
        };
        match part {
            Part::Text(text) => {
                if !text.contains("[..]") {
                    return actual
                        .strip_prefix(text)
                        .is_some_and(|s| self.matches(rest, s));
                }
                let expected = text.as_str().into_data();
                let filter = NormalizeToExpected::new().redact();
                splits(actual, rest.is_empty()).any(|(candidate, tail)| {
                    filter.normalize(candidate.into_data(), &expected) == expected
                        && self.matches(rest, tail)
                })
            }
            Part::Reference(name, prefix, _) => {
                let value = match self.bindings.reference(name, *prefix) {
                    Ok(value) => value,
                    Err(err) => return self.fail(rest.len(), err),
                };
                if let Some(tail) = actual.strip_prefix(value)
                    && (!rest.is_empty() || tail.is_empty())
                {
                    return self.matches(rest, tail);
                }
                let reason = match prefix {
                    Some(len) => format!("expected the first {len} characters of {name}"),
                    None => format!("expected {name}"),
                };
                self.fail(rest.len(), reason)
            }
            Part::Capture(name, constraint) => {
                if let Err(err) = self.bindings.ensure_unbound(name) {
                    return self.fail(rest.len(), err);
                }
                self.patterns
                    .matches(constraint, actual, rest.is_empty(), |value, tail| {
                        self.bindings.0.insert(
                            name.clone(),
                            Binding {
                                value: value.to_owned(),
                                location: self.location.to_owned(),
                            },
                        );
                        if self.matches(rest, tail) {
                            return true;
                        }
                        self.bindings.0.remove(name);
                        false
                    })
            }
        }
    }
}

/// Split only at character boundaries. The last part consumes the whole remainder.
fn splits(text: &str, last: bool) -> impl Iterator<Item = (&str, &str)> {
    text.char_indices()
        .take_while(move |_| !last)
        .map(|(i, _)| text.split_at(i))
        .chain(std::iter::once((text, "")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ExitStatus, syntax::Line};

    #[test]
    fn diff_only_expands_resolved_references() {
        let mut bindings = Bindings::default();
        bindings.bind("a", "é🦀abc".into()).unwrap();
        bindings.bind("b", "[=a]".into()).unwrap();
        let line =
            Line::parse(r#"["[=a]" ≕ literal] [ =a:2 ] [=b] [=missing] [=a:99] [ .. ]"#.into())
                .unwrap();
        assert_eq!(
            bindings.expected(&line),
            "[\"[=a]\" ≕ literal] é🦀 [=a] [=missing] [=a:99] [ .. ]\n"
        );
    }

    #[test]
    fn failed_assertion_discards_tentative_bindings() {
        let assertion = Assertion {
            path: "test.md".into(),
            source: "echo".into(),
            command: "echo".into(),
            args: vec![],
            expected: vec![
                Line::parse("[=:id]".into()).unwrap(),
                Line::parse("[=id]".into()).unwrap(),
            ],
            exit: ExitStatus::Success,
            line: 2,
        };
        let bindings = Bindings::default();
        assert!(
            bindings
                .check(
                    &assertion,
                    b"a\nb\n",
                    "stdout",
                    &Assert::new(),
                    &Patterns::default()
                )
                .is_err()
        );
        assert!(bindings.reference("id", None).is_err());
        let next = bindings
            .check(
                &assertion,
                b"b\r\nb\r\n",
                "stdout",
                &Assert::new(),
                &Patterns::default(),
            )
            .unwrap();
        assert_eq!(next.reference("id", None).unwrap(), "b");
    }
}
