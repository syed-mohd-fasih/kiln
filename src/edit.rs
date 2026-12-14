//! Small, targeted edits to files created by native tooling.
//!
//! Each edit either applies cleanly or fails: an anchor that has moved or a
//! file in an unexpected shape is an error, never a silent partial change.
//! All functions are pure (text in, text out) so they are easy to test.

use std::fmt;

use anyhow::{Context, Result, bail};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Set `KEY=value` lines in a dotenv file. An active line is replaced, else
    /// a commented-out `# KEY=` line is uncommented, else the key is appended.
    SetEnv(Vec<(String, String)>),
    /// Set a value in a JSON file at a JSON pointer (`/a/b`), creating
    /// intermediate objects as needed.
    SetJson { pointer: String, value: Value },
    /// Insert `text` on the lines after the line containing `anchor`, which
    /// must appear exactly once.
    InsertAfter { anchor: String, text: String },
    /// Append `text` to the end of the file.
    Append(String),
}

impl Edit {
    pub fn set_env<K: Into<String>, V: Into<String>>(
        pairs: impl IntoIterator<Item = (K, V)>,
    ) -> Self {
        Edit::SetEnv(
            pairs
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }

    pub fn apply(&self, input: &str) -> Result<String> {
        match self {
            Edit::SetEnv(pairs) => Ok(set_env(input, pairs)),
            Edit::SetJson { pointer, value } => set_json(input, pointer, value.clone()),
            Edit::InsertAfter { anchor, text } => insert_after(input, anchor, text),
            Edit::Append(text) => Ok(append(input, text)),
        }
    }
}

impl fmt::Display for Edit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Edit::SetEnv(pairs) => {
                let keys: Vec<_> = pairs.iter().map(|(k, _)| k.as_str()).collect();
                write!(f, "set {}", keys.join(", "))
            }
            Edit::SetJson { pointer, .. } => write!(f, "set {pointer}"),
            Edit::InsertAfter { anchor, .. } => write!(f, "insert after `{anchor}`"),
            Edit::Append(_) => write!(f, "append"),
        }
    }
}

fn set_env(input: &str, pairs: &[(String, String)]) -> String {
    let mut lines: Vec<String> = input.lines().map(str::to_string).collect();
    for (key, value) in pairs {
        let new_line = format!("{key}={value}");
        let is_active = |l: &str| l.trim_start().starts_with(&format!("{key}="));
        let is_commented = |l: &str| {
            l.trim_start()
                .strip_prefix('#')
                .is_some_and(|rest| rest.trim_start().starts_with(&format!("{key}=")))
        };
        if let Some(i) = lines.iter().position(|l| is_active(l)) {
            lines[i] = new_line;
        } else if let Some(i) = lines.iter().position(|l| is_commented(l)) {
            lines[i] = new_line;
        } else {
            lines.push(new_line);
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

const BOM: char = '\u{feff}';

fn set_json(input: &str, pointer: &str, value: Value) -> Result<String> {
    // Some .NET templates start JSON files with a byte-order mark; keep it.
    let (bom, body) = match input.strip_prefix(BOM) {
        Some(rest) => (true, rest),
        None => (false, input),
    };
    let mut root: Value = serde_json::from_str(body).context("file is not valid JSON")?;

    let keys: Vec<&str> = pointer
        .strip_prefix('/')
        .with_context(|| format!("JSON pointer `{pointer}` must start with `/`"))?
        .split('/')
        .collect();
    let (last, parents) = keys.split_last().expect("split always yields one item");
    let mut node = &mut root;
    for key in parents {
        let Value::Object(map) = node else {
            bail!("cannot set {pointer}: `{key}` is inside a non-object");
        };
        node = map
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Default::default()));
    }
    let Value::Object(map) = node else {
        bail!("cannot set {pointer}: parent is not an object");
    };
    map.insert(last.to_string(), value);

    let mut out = String::new();
    if bom {
        out.push(BOM);
    }
    out.push_str(&serde_json::to_string_pretty(&root)?);
    out.push('\n');
    Ok(out)
}

fn insert_after(input: &str, anchor: &str, text: &str) -> Result<String> {
    let matches: Vec<usize> = input.match_indices(anchor).map(|(i, _)| i).collect();
    match matches.len() {
        0 => bail!("expected to find `{anchor}`, but it is not there"),
        1 => {}
        n => bail!("expected `{anchor}` once, found it {n} times"),
    }
    let line_end = input[matches[0]..]
        .find('\n')
        .map_or(input.len(), |i| matches[0] + i + 1);
    let mut out = String::with_capacity(input.len() + text.len() + 1);
    out.push_str(&input[..line_end]);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(text);
    if !text.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&input[line_end..]);
    Ok(out)
}

fn append(input: &str, text: &str) -> String {
    let mut out = input.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(text);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn env(pairs: &[(&str, &str)]) -> Edit {
        Edit::set_env(pairs.iter().copied())
    }

    #[test]
    fn set_env_replaces_uncomments_and_appends() {
        let input = "APP_NAME=Laravel\nDB_CONNECTION=sqlite\n# DB_HOST=127.0.0.1\n#DB_PORT=3306\n";
        let out = env(&[
            ("DB_CONNECTION", "pgsql"),
            ("DB_HOST", "127.0.0.1"),
            ("DB_PORT", "5432"),
            ("DB_PASSWORD", "change_me"),
        ])
        .apply(input)
        .unwrap();
        assert_eq!(
            out,
            "APP_NAME=Laravel\nDB_CONNECTION=pgsql\nDB_HOST=127.0.0.1\nDB_PORT=5432\nDB_PASSWORD=change_me\n"
        );
    }

    #[test]
    fn set_env_prefers_active_line_over_comment() {
        let out = env(&[("A", "2")]).apply("# A=0\nA=1\n").unwrap();
        assert_eq!(out, "# A=0\nA=2\n");
    }

    #[test]
    fn set_env_does_not_match_key_prefixes() {
        let out = env(&[("DB", "x")]).apply("DB_HOST=h\n").unwrap();
        assert_eq!(out, "DB_HOST=h\nDB=x\n");
    }

    #[test]
    fn set_json_creates_path_and_keeps_order_and_bom() {
        let input =
            "\u{feff}{\n  \"Logging\": { \"LogLevel\": { \"Default\": \"Information\" } }\n}";
        let edit = Edit::SetJson {
            pointer: "/ConnectionStrings/Default".into(),
            value: json!("Host=x"),
        };
        let out = edit.apply(input).unwrap();
        assert!(out.starts_with('\u{feff}'));
        let v: Value = serde_json::from_str(out.trim_start_matches('\u{feff}')).unwrap();
        assert_eq!(v["ConnectionStrings"]["Default"], "Host=x");
        assert_eq!(v["Logging"]["LogLevel"]["Default"], "Information");
        assert!(out.find("Logging").unwrap() < out.find("ConnectionStrings").unwrap());
    }

    #[test]
    fn set_json_overwrites_existing_value() {
        let edit = Edit::SetJson {
            pointer: "/profiles/http/url".into(),
            value: json!("b"),
        };
        let out = edit
            .apply(r#"{"profiles":{"http":{"url":"a","x":1}}}"#)
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v, json!({"profiles": {"http": {"url": "b", "x": 1}}}));
    }

    #[test]
    fn set_json_rejects_non_object_parent_and_bad_json() {
        let edit = Edit::SetJson {
            pointer: "/a/b".into(),
            value: json!(1),
        };
        assert!(edit.apply(r#"{"a": 5}"#).is_err());
        assert!(edit.apply("not json").is_err());
    }

    #[test]
    fn insert_after_anchor_line() {
        let edit = Edit::InsertAfter {
            anchor: "var app = builder.Build();".into(),
            text: "app.UseCors();".into(),
        };
        let out = edit.apply("a\nvar app = builder.Build();\nb\n").unwrap();
        assert_eq!(out, "a\nvar app = builder.Build();\napp.UseCors();\nb\n");
    }

    #[test]
    fn insert_after_requires_exactly_one_anchor() {
        let edit = Edit::InsertAfter {
            anchor: "X".into(),
            text: "y".into(),
        };
        assert!(
            edit.apply("nothing here\n")
                .unwrap_err()
                .to_string()
                .contains("not there")
        );
        assert!(
            edit.apply("X\nX\n")
                .unwrap_err()
                .to_string()
                .contains("2 times")
        );
    }

    #[test]
    fn insert_after_last_line_without_newline() {
        let edit = Edit::InsertAfter {
            anchor: "end".into(),
            text: "more\n".into(),
        };
        assert_eq!(edit.apply("end").unwrap(), "end\nmore\n");
    }

    #[test]
    fn append_adds_missing_newline() {
        assert_eq!(Edit::Append("x\n".into()).apply("a").unwrap(), "a\nx\n");
        assert_eq!(Edit::Append("x\n".into()).apply("a\n").unwrap(), "a\nx\n");
    }
}
