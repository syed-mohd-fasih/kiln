//! Loose version parsing for tool `--version` output.

/// The first `x.y[.z]` in `text` (e.g. `v22.20.0`, `PHP 8.5.13 (cli)`,
/// `Composer version 2.11.4 2026-12-09`). Missing parts count as 0.
pub fn parse(text: &str) -> Option<(u64, u64, u64)> {
    let bytes = text.as_bytes();
    for start in 0..bytes.len() {
        if !bytes[start].is_ascii_digit() || (start > 0 && bytes[start - 1].is_ascii_digit()) {
            continue;
        }
        let candidate: String = text[start..]
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        let parts: Vec<u64> = candidate
            .split('.')
            .take(3)
            .map_while(|p| p.parse().ok())
            .collect();
        // A bare number ("2026") is not a version; require a dot unless the
        // whole input is just that number (as in a minimum like "10").
        if parts.len() >= 2 || (parts.len() == 1 && text.trim() == candidate) {
            return Some((
                parts[0],
                *parts.get(1).unwrap_or(&0),
                *parts.get(2).unwrap_or(&0),
            ));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_tool_output() {
        assert_eq!(parse("v22.20.0"), Some((22, 20, 0)));
        assert_eq!(
            parse("PHP 8.5.13 (cli) (built: Nov 19 2026 14:21:43) (NTS)"),
            Some((8, 5, 13))
        );
        assert_eq!(
            parse("Composer version 2.11.4 2026-12-09 16:36:26"),
            Some((2, 11, 4))
        );
        assert_eq!(parse("10.0.114"), Some((10, 0, 114)));
        assert_eq!(parse("8.3"), Some((8, 3, 0)));
        assert_eq!(parse("10"), Some((10, 0, 0)));
    }

    #[test]
    fn rejects_text_without_a_version() {
        assert_eq!(parse("command not found"), None);
        assert_eq!(parse("built in 2026"), None);
    }

    #[test]
    fn compares_numerically() {
        assert!(parse("10.0") > parse("9.9.9"));
        assert!(parse("8.10") > parse("8.3"));
    }
}
