//! Finding the parameters of a statement, outside its strings and comments.
//!
//! A Durable Object binds every JavaScript number as REAL: an integer bound
//! there reads back as `typeof` real, as `'7.0'` in text, and `7/2` is 3.5.
//! A BigInt is refused. So the Durable Object backend writes each placeholder
//! bound to an integer as `CAST(?N AS INTEGER)` (Ticket 01, Step 0, rule 4).
//! The rewrite is plain text work, kept here so the native tests cover it.

use std::borrow::Cow;

/// Each placeholder in `sql`: its byte range and its 1-based parameter index.
/// A bare `?` takes the index after the largest one so far, as SQLite does.
pub fn placeholders(sql: &str) -> Vec<(std::ops::Range<usize>, usize)> {
    let bytes = sql.as_bytes();
    let mut found = Vec::new();
    let mut largest = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            quote @ (b'\'' | b'"' | b'`') => {
                // A doubled quote is an escaped quote inside the literal.
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == quote {
                        if bytes.get(i + 1) == Some(&quote) {
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                i += 1;
            }
            b'[' => {
                while i < bytes.len() && bytes[i] != b']' {
                    i += 1;
                }
                i += 1;
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i += 2;
                while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                    i += 1;
                }
                i += 2;
            }
            b'?' => {
                let start = i;
                i += 1;
                let digits = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let index = if i > digits {
                    sql[digits..i].parse().unwrap_or(0)
                } else {
                    largest + 1
                };
                largest = largest.max(index);
                found.push((start..i, index));
            }
            _ => i += 1,
        }
    }
    found
}

/// `sql` with every placeholder whose parameter `is_integer` says is an
/// integer written as `CAST(?N AS INTEGER)`. Bare `?` become numbered, so the
/// indexes stay what SQLite would have given them.
pub fn cast_integer_parameters(sql: &str, is_integer: impl Fn(usize) -> bool) -> Cow<'_, str> {
    let found = placeholders(sql);
    if !found.iter().any(|(_, index)| is_integer(*index)) {
        return Cow::Borrowed(sql);
    }
    let mut out = String::with_capacity(sql.len() + found.len() * 20);
    let mut at = 0;
    for (range, index) in found {
        out.push_str(&sql[at..range.start]);
        if is_integer(index) {
            out.push_str(&format!("CAST(?{index} AS INTEGER)"));
        } else {
            out.push_str(&format!("?{index}"));
        }
        at = range.end;
    }
    out.push_str(&sql[at..]);
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(sql: &str) -> String {
        cast_integer_parameters(sql, |_| true).into_owned()
    }

    #[test]
    fn numbered_and_bare_placeholders_get_sqlite_indexes() {
        let found: Vec<usize> = placeholders("SELECT ?, ?3, ?, ?1, ?")
            .into_iter()
            .map(|(_, i)| i)
            .collect();
        assert_eq!(found, vec![1, 3, 4, 1, 5]);
    }

    #[test]
    fn integers_are_cast_and_text_is_left() {
        let sql = "UPDATE t SET a = ?1, b = ?2 WHERE id = ?3";
        let out = cast_integer_parameters(sql, |i| i != 3);
        assert_eq!(
            out,
            "UPDATE t SET a = CAST(?1 AS INTEGER), b = CAST(?2 AS INTEGER) WHERE id = ?3"
        );
    }

    #[test]
    fn nothing_to_cast_keeps_the_text() {
        let sql = "SELECT ? FROM t";
        assert!(matches!(
            cast_integer_parameters(sql, |_| false),
            Cow::Borrowed(_)
        ));
    }

    #[test]
    fn question_marks_in_strings_identifiers_and_comments_are_not_parameters() {
        let sql =
            "SELECT '?', 'it''s ?', \"col?\", `x?`, [y?] -- ? here\n, ? /* ? */ FROM t WHERE a = ?";
        assert_eq!(
            all(sql),
            "SELECT '?', 'it''s ?', \"col?\", `x?`, [y?] -- ? here\n, CAST(?1 AS INTEGER) /* ? */ FROM t WHERE a = CAST(?2 AS INTEGER)"
        );
    }

    #[test]
    fn a_repeated_numbered_parameter_is_cast_each_time() {
        assert_eq!(
            all("SELECT ?1 WHERE x = ?1 OR y = ?1"),
            "SELECT CAST(?1 AS INTEGER) WHERE x = CAST(?1 AS INTEGER) OR y = CAST(?1 AS INTEGER)"
        );
    }

    #[test]
    fn bare_placeholders_become_numbered_when_rewritten() {
        assert_eq!(
            cast_integer_parameters("SELECT ?, ? LIMIT ?", |i| i == 3),
            "SELECT ?1, ?2 LIMIT CAST(?3 AS INTEGER)"
        );
    }
}
