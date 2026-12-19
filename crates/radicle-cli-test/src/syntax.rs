//! Placeholders in a single expected line or a tokenized argument.

use std::ops::{Range, RangeInclusive};

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Line {
    pub source: String,
    pub parts: Vec<Part>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Part {
    Text(String),
    Capture(String, Constraint),
    /// Keep the source span so diagnostics can expand just this reference.
    Reference(String, Option<usize>, Range<usize>),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Constraint {
    Any,
    Literal(String),
    Word(String),
    Alphabet(String, RangeInclusive<usize>),
}

impl Constraint {
    fn parse(pattern: &str) -> Result<Self, String> {
        if matches!(pattern, "" | "..") {
            return Ok(Self::Any);
        }
        let (name, rest) = identifier(pattern)?;
        if rest.is_empty() {
            return Ok(Self::Word(name.to_owned()));
        }
        let invalid = || format!("invalid length in {pattern:?}, expected {{n}} or {{min,max}}");
        let length = |digits: &str| positive(digits).ok_or_else(invalid);
        let bounds = rest
            .strip_prefix('{')
            .and_then(|s| s.strip_suffix('}'))
            .ok_or_else(invalid)?;
        let range = match bounds.split_once(',') {
            Some((min, max)) => length(min)?..=length(max)?,
            None => {
                let n = length(bounds)?;
                n..=n
            }
        };
        if range.is_empty() {
            return Err(invalid());
        }
        Ok(Self::Alphabet(name.to_owned(), range))
    }
}

impl Line {
    pub fn parse(source: String) -> Result<Self, String> {
        let mut parts = parse(&source, true)?;
        for part in &mut parts {
            if let Part::Text(text) = part {
                *text = normalize(text);
            }
        }
        for pair in parts.windows(2) {
            if matches!(pair, [Part::Text(text), Part::Capture(_, Constraint::Any)] if text.ends_with("[..]"))
                || matches!(pair, [Part::Capture(_, Constraint::Any), Part::Text(text)] if text.starts_with("[..]"))
            {
                return Err("unconstrained capture next to a wildcard needs a separator".into());
            }
        }
        Ok(Self { source, parts })
    }
}

/// Normalize padded wildcards only in snapshot text.
fn normalize(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('[') {
        result.push_str(before);
        let dots = after.trim_start_matches(' ');
        let tail = dots.trim_start_matches('.');
        if dots.starts_with("..")
            && let Some(next) = tail.trim_start_matches(' ').strip_prefix(']')
        {
            result.push_str("[..]");
            rest = next;
        } else {
            result.push('[');
            rest = after;
        }
    }
    result.push_str(rest);
    result
}

/// Only references have special meaning in command arguments.
pub(super) fn parse(input: &str, output: bool) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut start = 0;
    for (pos, _) in input.match_indices('[') {
        // Skip brackets inside a literal we have already parsed.
        if pos < start {
            continue;
        }
        let body = input.split_at(pos + 1).1.trim_start();
        let close = |rest| {
            str::trim_start(rest)
                .strip_prefix(']')
                .ok_or_else(|| format!("expected closing ']' in [{body}"))
        };
        let (part, rest) = if let Some(rest) = body.strip_prefix('=')
            && !rest.starts_with(':')
        {
            let (name, prefix, rest) = reference(rest)?;
            let rest = close(rest)?;
            (
                Part::Reference(name.to_owned(), prefix, pos..input.len() - rest.len()),
                rest,
            )
        } else if output && let Some((capture, rest)) = definition(body)? {
            (capture, close(rest)?)
        } else {
            continue;
        };
        if pos > start {
            let text = input.split_at(pos).0.split_at(start).1;
            parts.push(Part::Text(text.to_owned()));
        } else if matches!(part, Part::Capture(_, Constraint::Any))
            && matches!(parts.last(), Some(Part::Capture(_, Constraint::Any)))
        {
            return Err("adjacent unconstrained captures need a separator".into());
        }
        start = input.len() - rest.len();
        parts.push(part);
    }
    let tail = input.split_at(start).1;
    if !tail.is_empty() {
        parts.push(Part::Text(tail.to_owned()));
    }
    Ok(parts)
}

fn positive(digits: &str) -> Option<usize> {
    digits
        .parse::<usize>()
        .ok()
        .filter(|n| *n > 0 && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn reference(body: &str) -> Result<(&str, Option<usize>, &str), String> {
    let (name, rest) = identifier(body)?;
    let (prefix, rest) = if let Some(rest) = rest.strip_prefix(':') {
        let (digits, rest) = rest.split_at(rest.find([' ', ']']).unwrap_or(rest.len()));
        let len = positive(digits)
            .ok_or_else(|| format!("invalid prefix length {digits:?} for {name}"))?;
        (Some(len), rest)
    } else {
        (None, rest)
    };
    Ok((name, prefix, rest))
}

/// Only interpret a pattern once we have seen the definition operator.
/// Ordinary bracketed text, including quoted strings and paths, stays literal.
fn definition(body: &str) -> Result<Option<(Part, &str)>, String> {
    fn operator(input: &str) -> Option<&str> {
        let input = input.trim_start();
        input.strip_prefix("=:").or_else(|| input.strip_prefix('≕'))
    }

    let (constraint, rest) = if body.starts_with('"') {
        let Some((value, rest)) = quoted(body) else {
            let field = body.split(['[', ']']).next().unwrap_or_default();
            if field.contains("=:") || field.contains('≕') {
                return Err(format!("unterminated constraint {body:?}"));
            }
            return Ok(None);
        };
        let Some(rest) = operator(rest) else {
            return Ok(None);
        };
        (Constraint::Literal(value), rest)
    } else {
        let Some(end) = body.find(['[', ']', '=', '≕']) else {
            return Ok(None);
        };
        let (pattern, rest) = body.split_at(end);
        let Some(rest) = operator(rest) else {
            return Ok(None);
        };
        (Constraint::parse(pattern.trim_end())?, rest)
    };
    let (name, rest) = identifier(rest.trim_start())?;
    Ok(Some((Part::Capture(name.to_owned(), constraint), rest)))
}

pub(super) fn identifier(input: &str) -> Result<(&str, &str), String> {
    let end = input
        .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .unwrap_or(input.len());
    let (name, rest) = input.split_at(end);
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(format!("invalid placeholder name in {input:?}"));
    }
    Ok((name, rest))
}

/// Brackets and definition operators inside quoted literals are data.
fn quoted(input: &str) -> Option<(String, &str)> {
    let mut chars = input.chars();
    chars.next();
    let mut value = String::new();
    while let Some(c) = chars.next() {
        if c == '"' {
            return Some((value, chars.as_str()));
        }
        if c == '\\' {
            let escaped = chars.next()?;
            if !matches!(escaped, '"' | '\\') {
                value.push(c);
            }
            value.push(escaped);
        } else {
            value.push(c);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders() {
        let parts = parse(
            r#"[foo] [ =:a  ] ["a.[]\"" ≕ b] [oid=:c][ =a:7 ] [=c]"#,
            true,
        )
        .unwrap();
        assert_eq!(
            parts,
            [
                Part::Text("[foo] ".into()),
                Part::Capture("a".into(), Constraint::Any),
                Part::Text(" ".into()),
                Part::Capture("b".into(), Constraint::Literal("a.[]\"".into())),
                Part::Text(" ".into()),
                Part::Capture("c".into(), Constraint::Word("oid".into())),
                Part::Reference("a".into(), Some(7), 40..48),
                Part::Text(" ".into()),
                Part::Reference("c".into(), None, 49..53),
            ]
        );
        assert_eq!(
            parse("[=:a] [oid≕b] [..]", false).unwrap(),
            [Part::Text("[=:a] [oid≕b] [..]".into())]
        );
    }

    #[test]
    fn alphabet_lengths() {
        assert_eq!(
            parse("[base16{7}=:id][jj{2,8} ≕ change]", true).unwrap(),
            [
                Part::Capture("id".into(), Constraint::Alphabet("base16".into(), 7..=7)),
                Part::Capture("change".into(), Constraint::Alphabet("jj".into(), 2..=8)),
            ]
        );
    }

    #[test]
    fn padded_wildcards() {
        assert_eq!(
            normalize("[..  ][ ... ] [[] [....] [.] [..x] [[ .. ]] [.."),
            "[..][..] [[] [..] [.] [..x] [[..]] [.."
        );
    }

    #[test]
    fn definition_operators() {
        for pattern in ["", "..", "oid", r#""a=:b≕c""#, "base16{7}", "jj{1,8}"] {
            let ascii = parse(&format!("[{pattern}=:id]"), true).unwrap();
            assert!(matches!(ascii.as_slice(), [Part::Capture(name, _)] if name == "id"));
            for op in ["=:", "≕"] {
                for input in [
                    format!("[{pattern}{op}id]"),
                    format!("[ {pattern} {op} id  ]"),
                ] {
                    assert_eq!(parse(&input, true).unwrap(), ascii);
                }
            }
        }
        assert_eq!(
            parse("[=:id]", true).unwrap(),
            parse("[..≕id]", true).unwrap()
        );
    }

    #[test]
    fn ordinary_brackets() {
        let text = r#"[foo] [..] [..:old=oid] ["x=:y"] [/tmp] [abc=def]"#;
        assert_eq!(parse(text, true).unwrap(), [Part::Text(text.into())]);
        assert_eq!(
            parse("[nested [oid≕id]]", true).unwrap(),
            [
                Part::Text("[nested ".into()),
                Part::Capture("id".into(), Constraint::Word("oid".into())),
                Part::Text("]".into()),
            ]
        );
    }

    #[test]
    fn malformed() {
        for input in [
            "[=:]",
            "[≕1]",
            "[oid ≕ ]",
            "[..=:..:a]",
            "[=]",
            "[=1]",
            "[=x",
            "[=:x=]",
            "[=:a][ .. ≕ b ]",
            "[base16{}=:a]",
            "[base16{0}=:a]",
            "[base16{3,2}=:a]",
            "[base16{2,}=:a]",
            "[base16{,3}=:a]",
            "[base16{+2}=:a]",
            "[base16{1,2,3}=:a]",
            "[base16{7=:a]",
            "[base16{9999999999999999999999}=:a]",
            r#"["abc≕x]"#,
            "[=x:]",
            "[=x:0]",
            "[=x:-1]",
            "[=x:bad]",
            "[b!=:a]",
            "[oid=:x",
        ] {
            assert!(parse(input, true).is_err(), "{input}");
        }
    }
}
