//! Regex-based, English-biased classification: which of the 7 request types
//! a piece of text is, and whether it carries a satisfaction signal.

mod categories;
mod request_type;
mod signals;

pub use categories::classify;
pub use request_type::RequestType;
pub use signals::signal;

use regex::Regex;

fn compile(patterns: &[&str]) -> Vec<Regex> {
    patterns
        .iter()
        .map(|pattern| Regex::new(pattern).expect("static classifier regex must compile"))
        .collect()
}
