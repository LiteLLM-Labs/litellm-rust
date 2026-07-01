use std::sync::OnceLock;

use regex::Regex;

use super::compile;

const POSITIVE_PATTERNS: &[&str] = &[
    r"(?i)\bthanks?( you)?\b",
    r"(?i)\bperfect\b",
    r"(?i)\bexactly\b",
    r"(?i)\bthat worked\b",
    r"(?i)\bgreat job\b",
    r"(?i)\bawesome\b",
    r"(?i)\bnailed it\b",
    r"(?i)\bworks now\b",
    r"(?i)\ball good\b",
    r"(?i)\bthat'?s correct\b",
    r"(?i)\blgtm\b",
];

const NEGATIVE_PATTERNS: &[&str] = &[
    r"(?i)\bthat'?s wrong\b",
    r"(?i)\b(didn'?t|doesn'?t|does not|did not) work\b",
    r"(?i)\bnot what i (asked|wanted|meant)\b",
    r"(?i)\btry again\b",
    r"(?i)\bincorrect\b",
    r"(?i)\bthat'?s not right\b",
    r"(?i)\bstill (broken|failing|wrong)\b",
];

fn positive_signals() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| compile(POSITIVE_PATTERNS))
}

fn negative_signals() -> &'static Vec<Regex> {
    static PATTERNS: OnceLock<Vec<Regex>> = OnceLock::new();
    PATTERNS.get_or_init(|| compile(NEGATIVE_PATTERNS))
}

/// Returns `Some(1.0)` for a positive satisfaction signal, `Some(0.0)` for a
/// negative one, or `None` if the text carries no detectable signal.
/// Negative phrasing is checked first since it's the rarer, more specific
/// case (e.g. "didn't work" should never be read as positive).
pub fn signal(text: &str) -> Option<f64> {
    if negative_signals()
        .iter()
        .any(|pattern| pattern.is_match(text))
    {
        return Some(0.0);
    }
    if positive_signals()
        .iter()
        .any(|pattern| pattern.is_match(text))
    {
        return Some(1.0);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_positive_signal() {
        assert_eq!(signal("perfect, that worked. thanks!"), Some(1.0));
    }

    #[test]
    fn detects_negative_signal() {
        assert_eq!(signal("that's wrong, try again"), Some(0.0));
    }

    #[test]
    fn detects_no_signal_on_neutral_text() {
        assert_eq!(signal("now add error handling for missing files"), None);
    }
}
