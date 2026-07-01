use serde::{Deserialize, Serialize};

/// The 7 request types the adaptive router classifies conversations into.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestType {
    CodeGeneration,
    CodeUnderstanding,
    TechnicalDesign,
    AnalyticalReasoning,
    Writing,
    FactualLookup,
    General,
}

impl RequestType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CodeGeneration => "code_generation",
            Self::CodeUnderstanding => "code_understanding",
            Self::TechnicalDesign => "technical_design",
            Self::AnalyticalReasoning => "analytical_reasoning",
            Self::Writing => "writing",
            Self::FactualLookup => "factual_lookup",
            Self::General => "general",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "code_generation" => Self::CodeGeneration,
            "code_understanding" => Self::CodeUnderstanding,
            "technical_design" => Self::TechnicalDesign,
            "analytical_reasoning" => Self::AnalyticalReasoning,
            "writing" => Self::Writing,
            "factual_lookup" => Self::FactualLookup,
            "general" => Self::General,
            _ => return None,
        })
    }

    pub fn all() -> [Self; 7] {
        [
            Self::CodeGeneration,
            Self::CodeUnderstanding,
            Self::TechnicalDesign,
            Self::AnalyticalReasoning,
            Self::Writing,
            Self::FactualLookup,
            Self::General,
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_type_round_trips_through_str() {
        for request_type in RequestType::all() {
            assert_eq!(
                RequestType::parse(request_type.as_str()),
                Some(request_type)
            );
        }
    }
}
