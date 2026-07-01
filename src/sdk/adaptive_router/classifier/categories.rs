use std::sync::OnceLock;

use regex::Regex;

use super::{compile, RequestType};

struct Category {
    request_type: RequestType,
    patterns: Vec<Regex>,
}

/// Specific categories only — `General` is the fallback when nothing matches.
const CATEGORY_PATTERNS: &[(RequestType, &[&str])] = &[
    (
        RequestType::CodeGeneration,
        &[
            r"(?i)\b(write|implement|create|build|generate)\b.{0,40}\b(function|script|code|class|program|api|endpoint|method|module)\b",
            r"(?i)\bwrite (a|an|the|me)\b.*\b(python|javascript|typescript|rust|golang|go|java|c\+\+|sql)\b",
            r"(?i)\bfix (this|the) bug\b",
            r"(?i)\brefactor\b",
            r"(?i)\badd error handling\b",
        ],
    ),
    (
        RequestType::CodeUnderstanding,
        &[
            r"(?i)\bexplain (what|how|why)\b",
            r"(?i)\bwhat does (this|that|the) (function|code|script|class) do\b",
            r"(?i)\bhow does (this|that|the) (function|code|script|class) work\b",
            r"(?i)\bwalk me through (this|that) code\b",
            r"(?i)\bwhat is this code doing\b",
        ],
    ),
    (
        RequestType::TechnicalDesign,
        &[
            r"(?i)\bhow should i design\b",
            r"(?i)\b(api|system|database|schema) design\b",
            r"(?i)\barchitecture\b",
            r"(?i)\bdesign (a|an|the) (system|api|service|schema|database)\b",
            r"(?i)\btrade-?offs?\b",
        ],
    ),
    (
        RequestType::AnalyticalReasoning,
        &[
            r"(?i)\bcalculate\b",
            r"(?i)\bprobability\b",
            r"(?i)\bsolve\b",
            r"(?i)\bprove\b",
            r"(?i)\bproof\b",
            r"(?i)\bhow many\b",
            r"(?i)\bwhat'?s the (sum|product|average|result)\b",
            r"[0-9]+\s*[+\-*/]\s*[0-9]+",
        ],
    ),
    (
        RequestType::Writing,
        &[
            r"(?i)\bdraft\b",
            r"(?i)\bwrite (an?|the)\b.*\b(email|blog|article|essay|post|letter|story|poem)\b",
            r"(?i)\bcompose\b",
            r"(?i)\brewrite (this|that|the)\b",
            r"(?i)\bmake this sound\b",
        ],
    ),
    (
        RequestType::FactualLookup,
        &[
            r"(?i)\bwhat is (the )?capital of\b",
            r"(?i)^\s*(who|what|when|where) (is|was|are|were)\b",
            r"(?i)\bdefine\b",
            r"(?i)\bhow many\b.*\b(are there|exist)\b",
        ],
    ),
];

fn categories() -> &'static Vec<Category> {
    static CATEGORIES: OnceLock<Vec<Category>> = OnceLock::new();
    CATEGORIES.get_or_init(|| {
        CATEGORY_PATTERNS
            .iter()
            .map(|(request_type, patterns)| Category {
                request_type: *request_type,
                patterns: compile(patterns),
            })
            .collect()
    })
}

/// Classifies a single piece of text (typically the latest user turn) into
/// one of the 7 request types, defaulting to `General` when nothing matches.
pub fn classify(text: &str) -> RequestType {
    let mut best = RequestType::General;
    let mut best_score = 0usize;
    for category in categories() {
        let score = category
            .patterns
            .iter()
            .filter(|pattern| pattern.is_match(text))
            .count();
        if score > best_score {
            best_score = score;
            best = category.request_type;
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_code_generation() {
        assert_eq!(
            classify("build me a python script that parses CSV"),
            RequestType::CodeGeneration
        );
        assert_eq!(
            classify("write me a Python sort function"),
            RequestType::CodeGeneration
        );
    }

    #[test]
    fn classifies_code_understanding() {
        assert_eq!(
            classify("explain what this function does"),
            RequestType::CodeUnderstanding
        );
    }

    #[test]
    fn classifies_technical_design() {
        assert_eq!(
            classify("how should I design this API?"),
            RequestType::TechnicalDesign
        );
    }

    #[test]
    fn classifies_analytical_reasoning() {
        assert_eq!(
            classify("calculate the probability that it rains tomorrow"),
            RequestType::AnalyticalReasoning
        );
    }

    #[test]
    fn classifies_writing() {
        assert_eq!(
            classify("draft an email to my team about the outage"),
            RequestType::Writing
        );
    }

    #[test]
    fn classifies_factual_lookup() {
        assert_eq!(
            classify("what is the capital of France?"),
            RequestType::FactualLookup
        );
    }

    #[test]
    fn classifies_general_as_fallback() {
        assert_eq!(classify("hello there"), RequestType::General);
    }
}
