//! A commit draft already separates files. Take paths from the host, never from patch text.

#[derive(Debug)]
pub(crate) struct InvalidDiff;

fn span(s: &str) -> Result<(u32, u32), InvalidDiff> {
    let (start, count) = s.split_once(',').unwrap_or((s, "1"));
    let start = start.parse().map_err(|_| InvalidDiff)?;
    let count = count.parse().map_err(|_| InvalidDiff)?;
    if start == 0 && count != 0 {
        return Err(InvalidDiff);
    }
    Ok((start, count))
}

/// Visit additions at their zero-based line in the selected version of the file.
/// A cut-off hunk still yields its complete lines, then reports an incomplete scan.
pub(crate) fn additions<'a>(
    diff: &'a str,
    mut visit: impl FnMut(u32, &'a str),
) -> Result<(), InvalidDiff> {
    let (mut removed, mut added, mut line) = (0u32, 0u32, 0u32);
    let mut in_patch = false;
    for row in diff.lines() {
        if row.starts_with("@@") {
            if removed != 0 || added != 0 {
                return Err(InvalidDiff);
            }
            let header = row.strip_prefix("@@ -").ok_or(InvalidDiff)?;
            let (old, rest) = header.split_once(" +").ok_or(InvalidDiff)?;
            let (new, _) = rest.split_once(" @@").ok_or(InvalidDiff)?;
            (_, removed) = span(old)?;
            let start;
            (start, added) = span(new)?;
            line = start.saturating_sub(1);
            in_patch = true;
        } else if !in_patch {
            // Headers include +++ b/path; inside a hunk +++ is a real addition.
            if row.starts_with('+') && !row.starts_with("+++ ") {
                return Err(InvalidDiff);
            }
        } else if let Some(text) = row.strip_prefix('+') {
            added = added.checked_sub(1).ok_or(InvalidDiff)?;
            visit(line, text);
            line = line.checked_add(1).ok_or(InvalidDiff)?;
        } else if row.starts_with('-') {
            removed = removed.checked_sub(1).ok_or(InvalidDiff)?;
        } else if row.starts_with(' ') || row.is_empty() {
            // diff.suppressBlankEmpty can omit the leading space on empty context.
            removed = removed.checked_sub(1).ok_or(InvalidDiff)?;
            added = added.checked_sub(1).ok_or(InvalidDiff)?;
            line = line.checked_add(1).ok_or(InvalidDiff)?;
        } else if !row.starts_with("\\ ") {
            return Err(InvalidDiff);
        }
    }
    if removed != 0 || added != 0 {
        return Err(InvalidDiff);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_multiple_hunks_and_distinguishes_headers_from_source() {
        let diff = "diff --git a/x b/x\n--- a/x\n+++ b/x\n\
                    @@ -1,3 +1,4 @@ fn demo()\n old\n-gone\n+++i;\n+@@ -3 +5 @@\n end\n\
                    @@ -24 +25 @@\n-x\n\\ No newline at end of file\n+y\n\\ No newline at end of file\n";
        let mut lines = vec![];
        additions(diff, |n, s| lines.push((n, s))).unwrap();
        assert_eq!(lines, [(1, "++i;"), (2, "@@ -3 +5 @@"), (24, "y")]);
    }

    #[test]
    fn handles_new_files_crlf_and_blank_context() {
        let mut out = vec![];
        let patch = "@@ -0,0 +1,2 @@\r\n+one\r\n+\r\n@@ -5 +7,2 @@\n\n+é\r\n";
        additions(patch, |i, s| out.push((i, s))).unwrap();
        assert_eq!(out, [(0, "one"), (1, ""), (7, "é")]);
    }

    #[test]
    fn accepts_deletion_only_and_metadata_only() {
        for diff in [
            "@@ -1 +0,0 @@\n-last line\n",
            "diff --git a/x b/y\nsimilarity index 100%\nrename from x\nrename to y\n",
            "old mode 100644\nnew mode 100755\n",
        ] {
            additions(diff, |_, _| panic!("unexpected addition")).unwrap();
        }
    }

    #[test]
    fn rejects_bad_counts_and_truncated_hunks_without_wrapping() {
        for diff in [
            "+no hunk",
            "@@ garbage",
            "@@ -0,0 +1,2 @@\n+cut",
            "@@ -1 +0,0 @@\n+wrong",
            "@@ -1 +1 @@\n@@ -1 +1 @@",
            "@@ -1 +99999999999 @@\n-old\n+new\n",
            "@@ -0,0 +4294967295,2 @@\n+a\n+b\n",
        ] {
            assert!(additions(diff, |_, _| {}).is_err(), "{diff}");
        }
    }
}
