#![forbid(unsafe_code)]
//! lifeboat-repo: file-level dedup repositories (Tier 0: rule shapes only).
//! rustic_core integration lands in Tier 1 per PRD sec 11 D1.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleOutcome {
    Included,
    ExcludedByRule,
    ExcludedByIgnoreFile,
    InLastSnapshot,
    ChangedSince,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleDecision {
    pub path: String,
    pub outcome: RuleOutcome,
    pub rule: String,
}

pub fn decide_stub(path: &str) -> RuleDecision {
    RuleDecision {
        path: path.to_string(),
        outcome: RuleOutcome::Included,
        rule: "tier0-default-include".to_string(),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn decision_round_trip() {
        let d = decide_stub("D:\\Dev\\repos\\lifeboatcraft\\README.md");
        let s = serde_json::to_string(&d).unwrap();
        let back: RuleDecision = serde_json::from_str(&s).unwrap();
        assert_eq!(d, back);
    }

    #[test]
    fn default_is_include() {
        assert_eq!(decide_stub("x").outcome, RuleOutcome::Included);
    }
}
