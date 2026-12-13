#![forbid(unsafe_code)]
//! lifeboat-app: Tier 1 egui workstation (CRAFT_MENU_BAR_STANDARD shell).
//! Planes: headless --smoke (CI gate) and the native window calling L1 in-process.

mod chat;
mod state;
mod theme;
mod views;

use crate::chat::{ChatMessage, ChatSend, Role};
use crate::state::{HelpTab, Page, SettingsTab};
use crate::theme::{apply_skin, handle_zoom, theme_toggle_button};
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--smoke") {
        let v = lifeboat_core::dispatch("status");
        println!("{v}");
        return;
    }
    let ui_prefs = state::load_ui();
    let app_prefs = state::load_app();
    let options = eframe::NativeOptions::default();
    let app = LifeboatApp::new(ui_prefs, app_prefs);
    if let Err(e) = eframe::run_native("LifeboatCraft", options, Box::new(|_| Ok(Box::new(app)))) {
        eprintln!("lifeboat-app exited: {e}");
    }
}

pub struct LifeboatApp {
    pub ui: state::UiPrefs,
    pub app_prefs: state::AppPrefs,
    pub settings_tab: SettingsTab,
    pub help_tab: HelpTab,
    pub show_chat: bool,
    pub show_palette: bool,
    pub palette_filter: String,
    pub show_shortcuts: bool,
    pub show_about: bool,
    pub show_licenses: bool,
    pub results: Vec<String>,
    pub decisions: Vec<lifeboat_repo::RuleDecision>,
    pub treemap_hover: Option<usize>,
    pub selected_rule: Option<String>,
    pub log: Vec<String>,
    pub messages: Vec<ChatMessage>,
    pub chat_input: String,
    pub chat_error: Option<String>,
    pub api_key: String,
    pub discovery: chat::Discovery,
    pub llm_test: Option<String>,
    pub image_path: String,
    pub image_store: String,
    pub image_password: String,
    pub image_result: Option<String>,
    skin_applied: Option<state::Skin>,
}

fn open_store_ui(
    dir: &std::path::Path,
    password: &str,
) -> Result<lifeboat_image::store::FileStore, String> {
    if password.trim().is_empty() {
        lifeboat_image::store::FileStore::open(dir).map_err(|e| e.to_string())
    } else {
        lifeboat_image::store::FileStore::open_encrypted(dir, password.trim())
            .map_err(|e| e.to_string())
    }
}

impl LifeboatApp {
    pub fn new(ui: state::UiPrefs, app_prefs: state::AppPrefs) -> Self {
        let mut prefs = app_prefs;
        if prefs.bundle.trim().is_empty() {
            prefs.bundle = "dev-repo-farm".to_string();
        }
        if prefs.sources_root.trim().is_empty() {
            prefs.sources_root = std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map_or_else(|| ".".to_string(), |h| h.to_string_lossy().into_owned());
        }
        LifeboatApp {
            ui,
            app_prefs: prefs,
            settings_tab: SettingsTab::Appearance,
            help_tab: HelpTab::GettingStarted,
            show_chat: true,
            show_palette: false,
            palette_filter: String::new(),
            show_shortcuts: false,
            show_about: false,
            show_licenses: false,
            results: Vec::new(),
            decisions: Vec::new(),
            treemap_hover: None,
            selected_rule: None,
            log: vec!["lifeboat-app started (Tier 1).".to_string()],
            messages: Vec::new(),
            chat_input: String::new(),
            chat_error: None,
            api_key: String::new(),
            discovery: chat::Discovery::default(),
            llm_test: None,
            image_path: String::new(),
            image_store: String::new(),
            image_password: String::new(),
            image_result: None,
            skin_applied: None,
        }
    }

    pub fn log(&mut self, line: &str) {
        self.log.push(line.to_string());
        if self.log.len() > 500 {
            let excess = self.log.len() - 500;
            self.log.drain(0..excess);
        }
    }

    pub fn tool_result(&mut self, cmd: &str) {
        let v = lifeboat_core::dispatch(cmd);
        let short = v.to_string();
        let shown = if short.len() > 900 {
            std::format!("{}...", &short[..900])
        } else {
            short
        };
        self.results.push(std::format!("{cmd} -> {shown}"));
        self.messages.push(ChatMessage {
            role: Role::Tool,
            text: shown,
            tool_name: Some(cmd.to_string()),
            latency_ms: None,
        });
        self.log(cmd);
    }

    pub fn run_farm_dry_run(&mut self) {
        let root = PathBuf::from(self.app_prefs.sources_root.trim());
        let max = 2000;
        self.decisions = match lifeboat_repo::bundle_by_name(self.app_prefs.bundle.trim()) {
            Some(b) => match b.dry_run(&root, max) {
                Ok(d) => d,
                Err(e) => {
                    self.log(&std::format!("dry-run failed: {e}"));
                    Vec::new()
                }
            },
            None => {
                self.log(&std::format!(
                    "unknown bundle: {}",
                    self.app_prefs.bundle.trim()
                ));
                Vec::new()
            }
        };
        let included = self
            .decisions
            .iter()
            .filter(|d| d.outcome == lifeboat_repo::RuleOutcome::Included)
            .count();
        self.results.push(std::format!(
            "dry-run {} on {}: {} seen, {included} included (wrote nothing)",
            self.app_prefs.bundle.trim(),
            root.to_string_lossy(),
            self.decisions.len()
        ));
        self.log("dry-run finished (nothing written).");
    }

    pub fn send_chat(&mut self) {
        let prompt = std::mem::take(&mut self.chat_input);
        self.messages.push(ChatMessage {
            role: Role::User,
            text: prompt.clone(),
            tool_name: None,
            latency_ms: None,
        });
        self.chat_error = None;
        match chat::send_once(
            self.app_prefs.llm.provider.trim(),
            self.app_prefs.llm.base_url.trim(),
            self.app_prefs.llm.model.trim(),
            self.api_key.trim(),
            prompt.trim(),
        ) {
            ChatSend::Sent { reply, latency_ms } => {
                self.messages.push(ChatMessage {
                    role: Role::Assistant,
                    text: reply,
                    tool_name: None,
                    latency_ms: Some(latency_ms),
                });
            }
            ChatSend::Failed { error } => {
                self.chat_error = Some(error);
            }
        }
    }

    pub fn retry_chat(&mut self) {
        if let Some(last_user) = self
            .messages
            .iter()
            .rev()
            .find(|m| m.role == Role::User)
            .map(|m| m.text.clone())
        {
            self.chat_input = last_user;
            self.send_chat();
        }
    }

    pub fn verify_image_ui(&mut self) {
        let path = std::path::PathBuf::from(self.image_path.trim());
        let store_dir = std::path::PathBuf::from(self.image_store.trim());
        let pw = std::mem::take(&mut self.image_password);
        let out = (|| -> Result<String, String> {
            let text =
                std::fs::read_to_string(&path).map_err(|e| std::format!("read descriptor: {e}"))?;
            let image: lifeboat_image::ImageFile =
                serde_json::from_str(&text).map_err(|e| std::format!("parse descriptor: {e}"))?;
            let store = open_store_ui(&store_dir, &pw)?;
            let bytes = lifeboat_image::verify_image(&image, &store).map_err(|e| e.to_string())?;
            Ok(std::format!(
                "verified {} chunks, {bytes} bytes",
                image.chunks.len()
            ))
        })();
        match out {
            Ok(s) => {
                self.image_result = Some(s.clone());
                self.log(&s);
            }
            Err(e) => {
                self.image_result = Some(e.clone());
                self.log(&e);
            }
        }
    }

    pub fn export_vhdx_ui(&mut self, allow_large: bool) {
        let path = std::path::PathBuf::from(self.image_path.trim());
        let store_dir = std::path::PathBuf::from(self.image_store.trim());
        let pw = std::mem::take(&mut self.image_password);
        let out = path.with_extension("vhdx");
        let out_s = out.to_string_lossy().to_string();
        let max = if allow_large {
            u64::MAX
        } else {
            lifeboat_vhdx::EXPORT_SIZE_CAP_DEFAULT
        };
        let r = (|| -> Result<String, String> {
            let text =
                std::fs::read_to_string(&path).map_err(|e| std::format!("read descriptor: {e}"))?;
            let image: lifeboat_image::ImageFile =
                serde_json::from_str(&text).map_err(|e| std::format!("parse descriptor: {e}"))?;
            let store = open_store_ui(&store_dir, &pw)?;
            let stats = lifeboat_vhdx::export_image(&image, &store, &out, max)
                .map_err(|e| e.to_string())?;
            Ok(std::format!(
                "exported {} ({} bytes, {} blocks)",
                stats.path,
                stats.virtual_bytes,
                stats.blocks_present
            ))
        })();
        match r {
            Ok(s) => {
                self.image_result = Some(s.clone());
                self.log(&s);
                let _ = out_s;
            }
            Err(e) => {
                self.image_result = Some(e.clone());
                self.log(&e);
            }
        }
    }

    pub fn test_llm(&mut self) {
        match chat::send_once(
            self.app_prefs.llm.provider.trim(),
            self.app_prefs.llm.base_url.trim(),
            self.app_prefs.llm.model.trim(),
            self.api_key.trim(),
            "Ping",
        ) {
            ChatSend::Sent { latency_ms, .. } => {
                self.llm_test = Some(std::format!("green: connected in {latency_ms} ms"));
            }
            ChatSend::Failed { error } => {
                self.llm_test = Some(std::format!("red: {error}"));
            }
        }
    }

    pub fn ctx_zoom(&mut self) {
        // Applied next frame via handle_zoom path; also persist immediately.
        state::save_ui(&self.ui);
    }
}

struct PaletteEntry {
    id: &'static str,
    label: &'static str,
}

const PALETTE: &[PaletteEntry] = &[
    PaletteEntry {
        id: "nav.home",
        label: "Go: Home",
    },
    PaletteEntry {
        id: "nav.sources",
        label: "Go: Sources + treemap",
    },
    PaletteEntry {
        id: "nav.rules",
        label: "Go: Rules",
    },
    PaletteEntry {
        id: "nav.repos",
        label: "Go: Repositories",
    },
    PaletteEntry {
        id: "nav.images",
        label: "Go: Images",
    },
    PaletteEntry {
        id: "nav.settings",
        label: "Go: Settings",
    },
    PaletteEntry {
        id: "nav.help",
        label: "Go: Help Center",
    },
    PaletteEntry {
        id: "tool.status",
        label: "Run: engine status",
    },
    PaletteEntry {
        id: "tool.dryrun",
        label: "Run: farm dry-run",
    },
    PaletteEntry {
        id: "tool.images",
        label: "Run: list images",
    },
    PaletteEntry {
        id: "view.chat",
        label: "Toggle: chat dock",
    },
    PaletteEntry {
        id: "view.zoomreset",
        label: "View: reset zoom 100%",
    },
];

impl LifeboatApp {
    fn palette_run(&mut self, id: &str) {
        match id {
            "nav.home" => self.ui.page = Page::Home,
            "nav.sources" => self.ui.page = Page::Sources,
            "nav.rules" => self.ui.page = Page::Rules,
            "nav.repos" => self.ui.page = Page::Repos,
            "nav.images" => self.ui.page = Page::Images,
            "nav.settings" => self.ui.page = Page::Settings,
            "nav.help" => self.ui.page = Page::Help,
            "tool.status" => self.tool_result("status"),
            "tool.dryrun" => self.run_farm_dry_run(),
            "tool.images" => self.tool_result("images"),
            "view.chat" => self.show_chat = !self.show_chat,
            "view.zoomreset" => {
                self.ui.zoom = 1.0;
                self.ctx_zoom();
            }
            _ => {}
        }
        self.show_palette = false;
        self.palette_filter.clear();
    }

    fn menu_bar(&mut self, ui: &mut egui::Ui) {
        let mut help_tab: Option<HelpTab> = None;
        egui::Panel::top("menu_bar").show(ui, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.menu_button("Backup", |ui| {
                    if ui.button("Dry-run repo farm...").clicked() {
                        self.ui.page = Page::Sources;
                        self.run_farm_dry_run();
                        ui.close();
                    }
                    if ui.button("Check image... (Tier 2)").clicked() {
                        self.log("check image: planned Tier 2, refused (not faked).");
                        ui.close();
                    }
                    if ui.button("Export VHDX... (Tier 1)").clicked() {
                        self.log("export VHDX: planned Tier 1 chunk 5, refused (not faked).");
                        ui.close();
                    }
                });
                ui.menu_button("View", |ui| {
                    if ui.button("Zoom in (Ctrl+=)").clicked() {
                        self.ui.zoom = (self.ui.zoom * 1.1).clamp(0.6, 2.5);
                        self.ctx_zoom();
                        ui.close();
                    }
                    if ui.button("Zoom out (Ctrl+-)").clicked() {
                        self.ui.zoom = (self.ui.zoom / 1.1).clamp(0.6, 2.5);
                        self.ctx_zoom();
                        ui.close();
                    }
                    if ui.button("Reset zoom 100% (Ctrl+0)").clicked() {
                        self.ui.zoom = 1.0;
                        self.ctx_zoom();
                        ui.close();
                    }
                    ui.separator();
                    for s in state::Skin::all() {
                        if ui.button(s.label()).clicked() {
                            self.ui.skin = *s;
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Window", |ui| {
                    if ui.button("Toggle chat dock").clicked() {
                        self.show_chat = !self.show_chat;
                        ui.close();
                    }
                    for p in Page::all() {
                        if ui.button(p.label()).clicked() {
                            self.ui.page = *p;
                            ui.close();
                        }
                    }
                });
                ui.menu_button("Help", |ui| {
                    if ui.button("Command Palette... (Ctrl+K)").clicked() {
                        self.show_palette = true;
                        ui.close();
                    }
                    if ui.button("Keyboard Shortcuts...").clicked() {
                        self.show_shortcuts = true;
                        ui.close();
                    }
                    ui.separator();
                    for t in HelpTab::all() {
                        if ui.button(std::format!("{}...", t.label())).clicked() {
                            help_tab = Some(*t);
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Licenses & Notices...").clicked() {
                        self.show_licenses = true;
                        ui.close();
                    }
                    if ui.button("About LifeboatCraft").clicked() {
                        self.show_about = true;
                        ui.close();
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let dark = !matches!(self.ui.skin, state::Skin::Light);
                    if theme_toggle_button(ui, dark) {
                        self.ui.skin = if dark {
                            state::Skin::Light
                        } else {
                            state::Skin::Dark
                        };
                    }
                    if ui.button("100%").on_hover_text("Reset zoom").clicked() {
                        self.ui.zoom = 1.0;
                        self.ctx_zoom();
                    }
                });
            });
        });
        if let Some(t) = help_tab {
            self.help_tab = t;
            self.ui.page = Page::Help;
        }
    }
}

impl eframe::App for LifeboatApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.skin_applied != Some(self.ui.skin) {
            apply_skin(&ctx, self.ui.skin);
            self.skin_applied = Some(self.ui.skin);
            state::save_ui(&self.ui);
        }
        if self.ui.zoom != ctx.zoom_factor() {
            ctx.set_zoom_factor(self.ui.zoom);
        }
        if let Some(next) = handle_zoom(&ctx, self.ui.zoom) {
            self.ui.zoom = next;
            self.ctx_zoom();
        }
        ctx.input(|i| {
            if (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(egui::Key::K) {
                self.show_palette = true;
            }
        });

        self.menu_bar(ui);

        egui::Panel::left("nav")
            .resizable(true)
            .default_size(190.0)
            .size_range(150.0..=320.0)
            .show(ui, |ui| {
                ui.heading("Lifeboat");
                for p in Page::all() {
                    if ui.selectable_label(self.ui.page == *p, p.label()).clicked() {
                        self.ui.page = *p;
                        state::save_ui(&self.ui);
                    }
                }
                ui.separator();
                ui.checkbox(&mut self.show_chat, "Chat dock");
                ui.weak("Tier 1");
            });

        if self.show_chat {
            egui::Panel::right("chat_dock")
                .default_size(360.0)
                .size_range(260.0..=600.0)
                .resizable(true)
                .show(ui, |ui| {
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                    ui.heading("Chat");
                    views::show_chat_dock(self, ui);
                });
        }

        views::show_page(self, ui);

        if self.show_palette {
            egui::Window::new("Command Palette")
                .collapsible(false)
                .show(&ctx, |ui| {
                    ui.text_edit_singleline(&mut self.palette_filter);
                    let f = self.palette_filter.to_lowercase();
                    let mut pick: Option<&str> = None;
                    for e in PALETTE {
                        if !f.is_empty()
                            && !e.label.to_lowercase().contains(&f)
                            && !e.id.contains(&f)
                        {
                            continue;
                        }
                        if ui.button(e.label).clicked() {
                            pick = Some(e.id);
                        }
                    }
                    if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                        self.show_palette = false;
                    }
                    if let Some(id) = pick {
                        self.palette_run(id);
                    }
                });
        }
        if self.show_shortcuts {
            egui::Window::new("Keyboard Shortcuts")
                .open(&mut self.show_shortcuts)
                .show(&ctx, |ui| {
                    for (k, what) in [
                        ("Ctrl+K / Ctrl+Shift+P", "Command palette"),
                        ("Ctrl+= / Ctrl+- / Ctrl+0", "Zoom in / out / reset"),
                        ("Ctrl+wheel", "Zoom"),
                        ("Enter / Shift+Enter", "Send chat / newline"),
                        ("Esc", "Close dialog"),
                    ] {
                        ui.monospace(std::format!("{k:28} {what}"));
                    }
                });
        }
        if self.show_about {
            egui::Window::new("About LifeboatCraft")
                .open(&mut self.show_about)
                .show(&ctx, |ui| {
                    ui.label("LifeboatCraft 0.1.0 (Tier 1). Clean-room backup imaging. 100% safe Rust. MIT OR Apache-2.0.");
                });
        }
        if self.show_licenses {
            egui::Window::new("Licenses & Notices")
                .open(&mut self.show_licenses)
                .show(&ctx, |ui| {
                    ui.label("MIT OR Apache-2.0. Third-party: egui/eframe, reqwest, tokio, serde, rusqlite (bundled SQLite), ignore, globset. forbid(unsafe_code) workspace-wide. No Hasleo code or assets.");
                });
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn app() -> LifeboatApp {
        LifeboatApp::new(state::UiPrefs::default(), state::AppPrefs::default())
    }

    #[test]
    fn palette_nav_changes_page() {
        let mut a = app();
        a.palette_run("nav.sources");
        assert_eq!(a.ui.page, Page::Sources);
    }

    #[test]
    fn palette_tools_call_bus() {
        let mut a = app();
        let before = a.results.len();
        a.palette_run("tool.status");
        assert_eq!(a.results.len(), before + 1);
    }

    #[test]
    fn gui_mcp_parity_on_status() {
        let gui = lifeboat_core::dispatch("status");
        assert_eq!(
            gui.get("app").and_then(|x| x.as_str()),
            Some("lifeboatcraft")
        );
    }

    #[test]
    fn unknown_bundle_logged_not_panicked() {
        let mut a = app();
        a.app_prefs.bundle = "nope".to_string();
        a.run_farm_dry_run();
        assert!(a.decisions.is_empty());
        assert!(a.log.iter().any(|l| l.contains("unknown bundle")));
    }
}
