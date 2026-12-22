//! Summarize the NUL-delimited output of `git merge-tree --messages -z`.

use std::collections::{BTreeMap, BTreeSet};

use radicle::git;

/// Git lists unmerged paths first, then one record per message. A single
/// rename can involve several paths. Only the type field is stable.
pub(super) fn describe<'a>(
    repo: &git::raw::Repository,
    tree: git::Oid,
    mut fields: impl Iterator<Item = &'a [u8]>,
) -> Option<String> {
    let files = fields.by_ref().take_while(|path| !path.is_empty()).count();
    let mut categories = BTreeMap::new();
    let mut contents = BTreeSet::new();
    let mut binary = BTreeSet::new();
    while let Some(count) = fields.next() {
        let count = std::str::from_utf8(count).ok()?.parse::<usize>().ok()?;
        let mut paths = fields.by_ref().take(count);
        let path = paths.next();
        paths.for_each(drop);
        let kind = std::str::from_utf8(fields.next()?).ok()?;
        fields.next()?; // Skip the localized message.
        let category = match kind {
            "CONFLICT (contents)" => {
                contents.insert(path?);
                continue;
            }
            "CONFLICT (binary)" => {
                binary.insert(path?);
                "binary"
            }
            "CONFLICT (distinct modes)" => "file mode",
            "CONFLICT (modify/delete)" => "modify/delete",
            "CONFLICT (file/directory)" => "file/directory",
            k if !k.starts_with("CONFLICT") => continue,
            k if k.contains("rename") => "rename",
            k if k.contains("submodule") => "submodule",
            _ => "other",
        };
        *categories.entry(category).or_insert(0) += 1;
    }

    // Git can report both "binary" and "contents" for the same path.
    let mut hunks = 0;
    let mut lines = 0;
    let tree = repo.find_tree(tree.into()).ok()?;
    for path in contents.difference(&binary) {
        let Ok(path) = std::str::from_utf8(path) else {
            continue;
        };
        let Ok(entry) = tree.get_path(path.as_ref()) else {
            continue;
        };
        let Ok(blob) = repo.find_blob(entry.id()) else {
            continue;
        };
        let (blocks, changed) = text_counts(blob.content());
        hunks += blocks;
        lines += changed;
    }

    let mut parts = Vec::new();
    for (count, noun) in [(files, "file"), (hunks, "text hunk"), (lines, "line")] {
        if count > 0 {
            let suffix = if count == 1 { "" } else { "s" };
            parts.push(format!("{count} {noun}{suffix}"));
        }
    }
    for (kind, count) in categories {
        parts.push(format!("{count} {kind}"));
    }
    if parts.is_empty() {
        return Some("merge conflict".to_owned());
    }
    Some(parts.join(", "))
}

/// Count lines from the two sides of each complete hunk, excluding the
/// optional common ancestor in diff3 and zdiff3 output.
fn text_counts(data: &[u8]) -> (usize, usize) {
    let mut hunks = 0;
    let mut lines = 0;
    let mut input = data.split(|b| *b == b'\n');
    while let Some(line) = input.next() {
        let width = line.iter().take_while(|b| **b == b'<').count();
        if width == 0 || line.get(width) != Some(&b' ') {
            continue;
        }
        let mut count = 0;
        let mut ancestor = false;
        let mut separated = false;
        for line in input.by_ref() {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let marker = |c| line.iter().take_while(|b| **b == c).count() == width;
            if !separated && marker(b'|') && line.get(width) == Some(&b' ') {
                ancestor = true;
            } else if !separated && line.len() == width && marker(b'=') {
                ancestor = false;
                separated = true;
            } else if separated && marker(b'>') && line.get(width) == Some(&b' ') {
                hunks += 1;
                lines += count;
                break;
            } else if !ancestor {
                count += 1;
            }
        }
    }
    (hunks, lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use radicle::test::fixtures;

    #[test]
    fn mixed_conflicts() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, initial) = fixtures::repository(&tmp);
        // Use the built-in merge drivers regardless of global attributes.
        let info = repo.path().join("info");
        std::fs::create_dir_all(&info).unwrap();
        std::fs::write(info.join("attributes"), "text merge=text\nbinary -merge\n").unwrap();
        let sig = repo.signature().unwrap();
        let commit = |parent, side: &str| {
            let parent = repo.find_commit(parent).unwrap();
            let mut tree = repo.treebuilder(None).unwrap();
            let mut add = |name: &str, data: &[u8]| {
                tree.insert(name, repo.blob(data).unwrap(), 0o100644)
                    .unwrap();
            };
            let text = format!("{side}\na\nb\nc\nd\ne\nf\ng\nh\n{side}\n");
            add("text", text.as_bytes());
            add("binary", format!("{side}\0").as_bytes());
            add(side, b"renamed");
            if side != "patch" {
                add("modify", side.as_bytes());
            }
            let tree = repo.find_tree(tree.write().unwrap()).unwrap();
            repo.commit(None, &sig, &sig, side, &tree, &[&parent])
                .unwrap()
        };
        let base = commit(initial, "base");
        let target = commit(base, "target");
        let head = commit(base, "patch");
        let line = super::super::conflicts(&repo, target.into(), head.into()).unwrap();
        // Renaming one file to two destinations leaves three unmerged paths.
        assert!(
            line.to_string()
                .contains("6 files, 2 text hunks, 4 lines, 1 binary, 1 modify/delete, 1 rename"),
            "{line}"
        );
    }

    #[test]
    fn counts_both_sides_without_the_ancestor() {
        let data = b"<<<< ours\r\nfirst\r\nsecond\r\n|||| base\r\noriginal\r\n====\r\nthird\r\n>>>> theirs\r\n";
        assert_eq!(text_counts(data), (1, 3));
    }

    #[test]
    fn reports_git_categories_without_parsing_the_message() {
        let tmp = tempfile::tempdir().unwrap();
        let (repo, head) = fixtures::repository(&tmp);
        let tree = repo.find_commit(head).unwrap().tree_id();
        let fields = [
            b"a".as_slice(),
            b"b",
            b"",
            b"1",
            b"a",
            b"CONFLICT (distinct modes)",
            b"...",
            b"1",
            b"b",
            b"CONFLICT (submodule lacks merge base)",
            b"...",
        ];
        assert_eq!(
            describe(&repo, tree.into(), fields.into_iter()).unwrap(),
            "2 files, 1 file mode, 1 submodule"
        );
    }
}
