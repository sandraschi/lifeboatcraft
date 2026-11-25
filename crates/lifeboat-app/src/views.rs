#![forbid(unsafe_code)]
//! Page views: Home, Sources (+treemap), Rules, Repos, Images, Settings, Help, Logs.
//! All actions route through lifeboat_core::dispatch or lifeboat_repo (same bus as CLI/MCP).

use crate::chat::{env_key_status, Role};
use crate::state::{HelpTab, Page, SettingsTab};
use crate::theme::{card_frame, ACCENT, AMBER};
use crate::LifeboatApp;

pub fn show_page(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    match app.ui.page {
        Page::Home => show_home(app, ui),
        Page::Sources => show_sources(app, ui),
        Page::Rules => show_rules(app, ui),
        Page::Repos => show_repos(app, ui),
        Page::Images => show_images(app, ui),
        Page::Settings => show_settings(app, ui),
        Page::Help => show_help(app, ui),
        Page::Logs => show_logs(app, ui),
    }
}

fn show_home(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("LifeboatCraft");
    ui.label("Clean-room Hasleo-class imaging: live backup, rescue media, dedup file repos.");
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui.button("Dry-run dev repo farm").clicked() {
            app.run_farm_dry_run();
        }
        if ui.button("Engine status").clicked() {
            app.tool_result("status");
        }
        if ui.button("Open Settings").clicked() {
            app.ui.page = Page::Settings;
        }
    });
    ui.add_space(8.0);
    card_frame(ui, ACCENT, |ui| {
        ui.strong("Last results");
        if app.results.is_empty() {
            ui.weak("No jobs yet. Run a dry-run to see decisions here.");
        } else {
            for line in app.results.iter().rev().take(6) {
                ui.monospace(line);
            }
        }
    });
    ui.add_space(8.0);
    card_frame(ui, AMBER, |ui| {
        ui.strong("Safety");
        ui.label("Restores and clones are plan-first: type the target disk id. MCP plans but never executes them. The running system disk can never be a target outside rescue media.");
    });
}

fn show_sources(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Sources");
    ui.horizontal(|ui| {
        ui.label("Root:");
        ui.text_edit_singleline(&mut app.app_prefs.sources_root);
        ui.label("Bundle:");
        egui::ComboBox::from_id_salt("bundle_pick")
            .selected_text(app.app_prefs.bundle.clone())
            .show_ui(ui, |ui| {
                for b in lifeboat_repo::shipped_bundles() {
                    ui.selectable_value(&mut app.app_prefs.bundle, b.name.clone(), b.name);
                }
            });
        if ui.button("Dry-run").clicked() {
            app.run_farm_dry_run();
        }
    });
    ui.add_space(6.0);
    if app.decisions.is_empty() {
        ui.weak("No decisions yet. Pick a root and press Dry-run (writes nothing).");
        return;
    }
    let included = app
        .decisions
        .iter()
        .filter(|d| d.outcome == lifeboat_repo::RuleOutcome::Included)
        .count();
    ui.label(std::format!(
        "{} paths, {included} included, {} excluded",
        app.decisions.len(),
        app.decisions.len().saturating_sub(included)
    ));
    // Treemap: top 60 by a pseudo-size (path depth weight), colored by outcome.
    let nodes: Vec<TileNode> = app
        .decisions
        .iter()
        .take(60)
        .map(|d| TileNode {
            label: d.path.clone(),
            size: (d.path.len().max(1)) as f64,
            included: d.outcome == lifeboat_repo::RuleOutcome::Included,
            rule: d.rule.clone(),
        })
        .collect();
    let labels: Vec<String> = nodes.iter().map(|n| n.label.clone()).collect();
    let before = app.treemap_hover;
    let event =
        egui_treemap::show_treemap(ui, &nodes, 280.0, app.ui.cushion, &mut app.treemap_hover);
    if let Some(egui_treemap::TreemapEvent::Clicked(i)) = event {
        if let Some(l) = labels.get(i) {
            app.selected_rule = Some(l.clone());
        }
    }
    let _ = before;
    if let Some(sel) = app.selected_rule.clone() {
        if let Some(d) = app.decisions.iter().find(|x| x.path == sel) {
            ui.add_space(4.0);
            ui.monospace(std::format!(
                "path={} outcome={:?} rule={}",
                d.path,
                d.outcome,
                d.rule
            ));
        }
    }
}

struct TileNode {
    label: String,
    size: f64,
    included: bool,
    rule: String,
}

impl egui_treemap::TreemapNode for TileNode {
    fn size(&self) -> f64 {
        self.size
    }
    fn label(&self) -> &str {
        if self.label.len() > 24 {
            &self.label[..24]
        } else {
            &self.label
        }
    }
    fn color(&self) -> Color32Alias {
        if self.included {
            egui::Color32::from_rgb(22, 101, 52)
        } else if self.rule.contains("Ignore") || self.rule.contains("ignore") {
            egui::Color32::from_rgb(100, 100, 100)
        } else {
            egui::Color32::from_rgb(139, 0, 0)
        }
    }
}

type Color32Alias = egui::Color32;

fn show_rules(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Rules and bundles");
    for b in lifeboat_repo::shipped_bundles() {
        ui.collapsing(std::format!("{} (v{})", b.name, b.version), |ui| {
            for r in &b.rules {
                ui.monospace(std::format!(
                    "{} inc={:?} exc={:?} max={:?} ignore_files={}",
                    r.name,
                    r.include_globs,
                    r.exclude_globs,
                    r.max_bytes,
                    r.honor_ignore_files
                ));
            }
        });
    }
    ui.weak("Rule bundles are versioned and shareable (PRD sec 11). Bundles after Tier 1 add Documents/Photos and Craft app data.");
    let _ = app;
}

fn show_repos(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Repositories");
    card_frame(ui, ACCENT, |ui| {
        ui.strong("File-level dedup repositories (rustic, Tier 5)");
        ui.label("Init, snapshot, list, restore, forget, check against local disks, SMB/NAS, SFTP, S3 and WebDAV. Engine: rustic_core (restic format, verified with stock restic check).");
        ui.weak("Tier 1 ships the dev-repo-farm dry-run only. No repository is created by this page yet.");
    });
    let _ = app;
}

fn show_images(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Images");
    ui.weak(
        "Catalogue lands in Tier 2 (lifeboat-store). Verify and export work file-by-file today.",
    );
    ui.horizontal(|ui| {
        ui.label("Descriptor:");
        ui.text_edit_singleline(&mut app.image_path);
        ui.label("Store:");
        ui.text_edit_singleline(&mut app.image_store);
    });
    ui.horizontal(|ui| {
        ui.label("Store password (empty = plaintext):");
        ui.add(egui::TextEdit::singleline(&mut app.image_password).password(true));
    });
    ui.horizontal(|ui| {
        if ui.button("List images").clicked() {
            app.tool_result("images");
        }
        if ui.button("Verify").clicked() {
            app.verify_image_ui();
        }
        if ui.button("Export VHDX").clicked() {
            app.export_vhdx_ui(false);
        }
    });
    if let Some(r) = app.image_result.clone() {
        ui.monospace(r);
    }
}

fn show_settings(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Settings");
    ui.horizontal(|ui| {
        for t in [
            SettingsTab::Appearance,
            SettingsTab::Sources,
            SettingsTab::Targets,
            SettingsTab::Safety,
            SettingsTab::Llm,
            SettingsTab::About,
        ] {
            let label = match t {
                SettingsTab::Appearance => "Appearance",
                SettingsTab::Sources => "Sources",
                SettingsTab::Targets => "Targets",
                SettingsTab::Safety => "Safety",
                SettingsTab::Llm => "LLM",
                SettingsTab::About => "About",
            };
            ui.selectable_value(&mut app.settings_tab, t, label);
        }
    });
    ui.separator();
    match app.settings_tab {
        SettingsTab::Appearance => {
            ui.strong("Appearance and Skins");
            for s in crate::state::Skin::all() {
                ui.selectable_value(&mut app.ui.skin, *s, s.label());
            }
            ui.add_space(4.0);
            ui.label("Cushion intensity");
            ui.add(egui::Slider::new(&mut app.ui.cushion, 0.0..=1.0));
            if ui.button("Reset zoom to 100%").clicked() {
                app.ui.zoom = 1.0;
                app.ctx_zoom();
            }
            ui.weak("Skins persist in %LOCALAPPDATA%\\lifeboatcraft\\ui.json. Rescue Amber previews the rescue-media theme.");
            let _skin = app.ui.skin;
        }
        SettingsTab::Sources => {
            ui.strong("Sources and Rules");
            ui.label("Default root and bundle for the Sources page:");
            ui.text_edit_singleline(&mut app.app_prefs.sources_root);
            ui.text_edit_singleline(&mut app.app_prefs.bundle);
            if ui.button("Save").clicked() {
                crate::state::save_app(&app.app_prefs);
                app.log("settings saved (non-secret only).");
            }
        }
        SettingsTab::Targets => {
            ui.strong("Repositories and Targets");
            ui.label("Local disks, SMB/NAS, SFTP, S3, WebDAV. Encryption + retention + schedules land with Tier 5 rustic integration.");
            ui.weak("Secrets only into encrypted repositories, never plaintext (PRD sec 11).");
            let _bundle = app.app_prefs.bundle.clone();
        }
        SettingsTab::Safety => {
            ui.strong("Safety policy");
            ui.label("Plan-first restores/clones (type-the-disk-id). Running-disk guard enforced in lifeboat-win. MCP plans but never executes restores/clones. Interrupted backups never damage the previous chain (temp + atomic rename).");
            let _root = app.app_prefs.sources_root.clone();
        }
        SettingsTab::Llm => show_llm_settings(app, ui),
        SettingsTab::About => {
            ui.strong("About LifeboatCraft");
            ui.label("Tier 1 workstation. MIT OR Apache-2.0. 100% safe Rust (forbid unsafe_code; VSS FFI in Tier 1 confined to lifeboat-win with documented invariants).");
            ui.label("Agentic DE Coop (MCP): run this app's tools inside Antigravity, Claude or Cursor without any LLM key:");
            ui.monospace("lifeboat-mcp mcp");
            ui.monospace(".\\start.ps1 -Mcp   # probe tools/list");
            ui.monospace(".\\start.ps1 -Smoke  # headless gate");
            let _root = app.app_prefs.sources_root.clone();
        }
    }
}

pub fn show_llm_settings(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.strong("LLM and Settings");
    ui.horizontal(|ui| {
        ui.label("Provider:");
        for p in ["ollama", "lmstudio", "openai-compat"] {
            ui.selectable_value(&mut app.app_prefs.llm.provider, p.to_string(), p);
        }
    });
    ui.horizontal(|ui| {
        ui.label("Base URL:");
        ui.text_edit_singleline(&mut app.app_prefs.llm.base_url);
    });
    ui.horizontal(|ui| {
        if ui.button("Discover local models").clicked() {
            app.discovery = crate::chat::discover();
            let first = app
                .discovery
                .ollama_models
                .first()
                .cloned()
                .or_else(|| app.discovery.lmstudio_models.first().cloned());
            if let Some(m) = first {
                if app.app_prefs.llm.model.is_empty() {
                    app.app_prefs.llm.model = m;
                }
            }
            app.log("LLM discovery ran (live probe, nothing invented).");
        }
        if ui.button("Save (key never saved)").clicked() {
            crate::state::save_app(&app.app_prefs);
            app.log("LLM settings saved (key stays in memory only).");
        }
    });
    if !app.discovery.ollama_models.is_empty() || !app.discovery.lmstudio_models.is_empty() {
        ui.collapsing("Discovered models (click to select)", |ui| {
            for m in app.discovery.ollama_models.clone() {
                if ui.button(std::format!("ollama: {m}")).clicked() {
                    app.app_prefs.llm.provider = "ollama".to_string();
                    app.app_prefs.llm.model = m;
                }
            }
            for m in app.discovery.lmstudio_models.clone() {
                if ui.button(std::format!("lmstudio: {m}")).clicked() {
                    app.app_prefs.llm.provider = "lmstudio".to_string();
                    app.app_prefs.llm.model = m;
                }
            }
        });
    } else {
        ui.weak("No local models discovered yet. Start Ollama or LM Studio, then Discover.");
    }
    if let Some(e) = app.discovery.last_error.clone() {
        ui.weak(e);
    }
    ui.horizontal(|ui| {
        ui.label("Model:");
        ui.text_edit_singleline(&mut app.app_prefs.llm.model);
    });
    ui.horizontal(|ui| {
        ui.label("API key (BYOK, memory only):");
        ui.add(egui::TextEdit::singleline(&mut app.api_key).password(true));
        if ui.button("Test connection").clicked() {
            app.test_llm();
        }
    });
    if let Some(r) = app.llm_test.clone() {
        ui.monospace(r);
    }
    ui.horizontal(|ui| {
        ui.checkbox(&mut app.app_prefs.llm.tools_on, "Tools for chat");
        ui.checkbox(&mut app.app_prefs.llm.transcripts_on, "Save transcripts");
    });
    ui.collapsing("Environment keys (SET / unset, values never shown)", |ui| {
        for (name, present) in env_key_status() {
            ui.monospace(std::format!(
                "{name}: {}",
                if present { "SET" } else { "unset" }
            ));
        }
    });
    ui.collapsing("Agentic DE Coop (MCP, no LLM key needed)", |ui| {
        ui.label("Use this app's tools and skills directly inside Antigravity, Claude or Cursor:");
        ui.monospace("lifeboat-mcp mcp");
        ui.monospace(".\\start.ps1 -Mcp");
        ui.monospace(".\\start.ps1 -Smoke");
    });
}

const HELP_TEXT: &[(&str, &str)] = &[
    ("Get Started", "1. Run engine status (Home). 2. Pick a root + bundle (Sources). 3. Press Dry-run. 4. Click a treemap tile to see the deciding rule. 5. Export nothing yet: Tier 1 is planning only."),
    ("Functions", "Image backup (system/disk/partition/file), file repos via rustic, clone + delta, rescue media from WinRE, VHDX export, Hyper-V restore-and-boot proof."),
    ("Usage (GUI, CLI & MCP)", "GUI: this window. CLI: lifeboat-mcp status|disks|volumes|images --json, backup dry-run --bundle B --path P, repo bundles. MCP: lifeboat-mcp mcp, then tools/list + tools/call (stdout is pure JSON-RPC)."),
    ("Tips & Tricks", "Dry-run the repo farm before any real backup. Verify repos with restic check. Rule bundles are versioned: start from dev-repo-farm and narrow."),
    ("Pitfalls & Safety", "Restore to the wrong disk is the failure mode: plan-first, type-the-disk-id, running-disk guard. MCP plans but never executes restores/clones. Secrets only into encrypted repos."),
    ("Planned Extensions", "Tier 2: system image, encryption, schedules. Tier 3: rescue media + restore + boot gate. Tier 4: clone/delta/universal restore. Tier 5: rustic repos + MagpieCraft link. Tier 6: BitLocker/ARM64 polish."),
];

fn show_help(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Help Center");
    ui.horizontal_wrapped(|ui| {
        for t in HelpTab::all() {
            ui.selectable_value(&mut app.help_tab, *t, t.label());
        }
    });
    ui.separator();
    match app.help_tab {
        HelpTab::GettingStarted => {
            ui.label(HELP_TEXT[0].1);
        }
        HelpTab::Functions => {
            ui.label(HELP_TEXT[1].1);
        }
        HelpTab::Usage => {
            ui.label(HELP_TEXT[2].1);
        }
        HelpTab::Tips => {
            ui.label(HELP_TEXT[3].1);
        }
        HelpTab::Pitfalls => {
            ui.label(HELP_TEXT[4].1);
        }
        HelpTab::Planned => {
            ui.label(HELP_TEXT[5].1);
        }
        HelpTab::Docs => {
            ui.label("Repo docs: README.md, HELP.md, docs/IMAGE_FORMAT.md, docs/DATA_LOSS_MODEL.md. PRD: mcp-central-docs/projects/lifeboatcraft/PRD.md.");
        }
        HelpTab::Licenses => {
            ui.label("MIT OR Apache-2.0. Third-party: egui/eframe (MIT/Apache), reqwest, tokio, serde, rusqlite (bundled SQLite), ignore, globset. No Hasleo code, assets or strings: clean-room implementation.");
        }
        HelpTab::About => {
            ui.label("LifeboatCraft Tier 1 workstation. Version 0.1.0. 100% safe Rust. Build date: local build. No telemetry, no accounts, local-first.");
        }
    }
}

fn show_logs(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.heading("Logs");
    egui::ScrollArea::vertical().show(ui, |ui| {
        if app.log.is_empty() {
            ui.weak("No events yet.");
        }
        for line in app.log.iter().rev().take(200) {
            ui.monospace(line);
        }
    });
}

/// Right-side chat dock (CHAT_SKILLS_AND_CHAT_STANDARD 3.7 UI contract).
pub fn show_chat_dock(app: &mut LifeboatApp, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        let pill = if app.app_prefs.llm.model.is_empty() {
            "no model - Settings".to_string()
        } else {
            std::format!("{}/{}", app.app_prefs.llm.provider, app.app_prefs.llm.model)
        };
        if ui.button(pill).on_hover_text("Open LLM settings").clicked() {
            app.ui.page = Page::Settings;
            app.settings_tab = SettingsTab::Llm;
        }
        ui.checkbox(&mut app.app_prefs.llm.tools_on, "Tools");
        if ui.button("Clear").clicked() {
            app.messages.clear();
        }
    });
    ui.separator();
    egui::ScrollArea::vertical()
        .max_height(ui.available_height() - 60.0)
        .show(ui, |ui| {
            if app.messages.is_empty() {
                ui.weak("Ask about backups, or fire a read tool with the chips below.");
            }
            for m in app.messages.clone() {
                let who = match m.role {
                    Role::User => "you",
                    Role::Assistant => "assistant",
                    Role::Tool => m.tool_name.as_deref().unwrap_or("tool"),
                };
                ui.strong(who);
                if m.text.len() > 600 {
                    ui.collapsing(std::format!("result ({} chars)", m.text.len()), |ui| {
                        ui.monospace(m.text.clone());
                    });
                } else {
                    ui.monospace(m.text.clone());
                }
                if let Some(ms) = m.latency_ms {
                    ui.weak(std::format!("{ms} ms"));
                }
            }
            if let Some(e) = app.chat_error.clone() {
                ui.colored_label(egui::Color32::from_rgb(248, 113, 113), e);
                ui.horizontal(|ui| {
                    if ui.button("Retry").clicked() {
                        app.retry_chat();
                    }
                    if ui.button("Settings").clicked() {
                        app.ui.page = Page::Settings;
                        app.settings_tab = SettingsTab::Llm;
                    }
                });
            }
        });
    ui.separator();
    ui.horizontal(|ui| {
        for (label, cmd) in [
            ("Status", "status"),
            ("Disks", "disks"),
            ("Images", "images"),
        ] {
            if ui.small_button(label).clicked() {
                app.tool_result(cmd);
            }
        }
    });
    ui.horizontal(|ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut app.chat_input)
                .hint_text("Ask the model (Enter sends)")
                .desired_width(ui.available_width() - 64.0),
        );
        let send = ui.button("Send").clicked()
            || (resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if send && !app.chat_input.trim().is_empty() {
            app.send_chat();
        }
    });
}
