#![forbid(unsafe_code)]
//! lifeboat-app: Tier 0 placeholder binary.
//! Full egui workstation (Home, Sources+treemap, Rules, Repos, Images,
//! Settings workspace, chat dock, Help Center) lands in Tier 1 per PRD sec 14.
//! This binary proves the L1 in-process call path and the --smoke gate.

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--smoke") {
        let v = lifeboat_core::dispatch("status");
        println!("{v}");
        return;
    }
    println!("lifeboat-app Tier 0 placeholder. Run with --smoke for the headless gate.");
    println!("Full egui workstation lands in Tier 1 (PRD sec 14).");
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn core_call_path_matches_mcp_plane() {
        let v = lifeboat_core::dispatch("status");
        assert_eq!(v.get("app").and_then(|a| a.as_str()), Some("lifeboatcraft"));
    }
}
