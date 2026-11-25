#![forbid(unsafe_code)]
//! lifeboat-rescue: rescue media builder (Tier 0: plan shapes only, Tier 3: WinRE).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RescueTarget {
    Usb { drive: String },
    Iso { file: String },
    BootMenu,
}

pub fn plan_rescue(target: &RescueTarget) -> serde_json::Value {
    serde_json::json!({
        "target": target,
        "note": "Tier 0 scaffold: rescue build lands in Tier 3.",
        "planned": true,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn plan_marks_planned() {
        let v = plan_rescue(&RescueTarget::BootMenu);
        assert_eq!(v.get("planned").and_then(|p| p.as_bool()), Some(true));
    }

    #[test]
    fn target_round_trip() {
        let t = RescueTarget::Iso {
            file: "lifeboat.iso".to_string(),
        };
        let s = serde_json::to_string(&t).unwrap();
        let back: RescueTarget = serde_json::from_str(&s).unwrap();
        assert_eq!(t, back);
    }
}
