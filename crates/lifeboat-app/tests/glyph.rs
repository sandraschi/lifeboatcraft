//! Tofu guard: no non-ASCII glyphs outside the verified safe set in app sources.
//! Status icons are vector-painted (theme.rs); text stays in egui's bundled font.

const SAFE: &[char] = &['°', '×', '·', '…'];

#[test]
#[allow(clippy::unwrap_used)]
fn glyph_allowlist() {
    let sources = [
        include_str!("../src/main.rs"),
        include_str!("../src/state.rs"),
        include_str!("../src/theme.rs"),
        include_str!("../src/views.rs"),
        include_str!("../src/chat.rs"),
    ];
    let mut bad: Vec<char> = Vec::new();
    for src in sources {
        for c in src.chars() {
            if !c.is_ascii() && !SAFE.contains(&c) && !bad.contains(&c) {
                bad.push(c);
            }
        }
    }
    assert!(
        bad.is_empty(),
        "non-allowlisted glyphs would render as tofu boxes: {bad:?}"
    );
}
