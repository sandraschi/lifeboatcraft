#![forbid(unsafe_code)]
//! App state, pages, persistence (non-secret only; API keys stay in memory).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Page {
    Home,
    Sources,
    Rules,
    Repos,
    Images,
    Settings,
    Help,
    Logs,
}

impl Page {
    pub fn all() -> &'static [Page] {
        &[
            Page::Home,
            Page::Sources,
            Page::Rules,
            Page::Repos,
            Page::Images,
            Page::Settings,
            Page::Help,
            Page::Logs,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Page::Home => "Home",
            Page::Sources => "Sources",
            Page::Rules => "Rules",
            Page::Repos => "Repositories",
            Page::Images => "Images",
            Page::Settings => "Settings",
            Page::Help => "Help",
            Page::Logs => "Logs",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Skin {
    Dark,
    Light,
    RescueAmber,
    BaroqueGold,
    RobotCircuit,
}

impl Skin {
    pub fn all() -> &'static [Skin] {
        &[
            Skin::Dark,
            Skin::Light,
            Skin::RescueAmber,
            Skin::BaroqueGold,
            Skin::RobotCircuit,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            Skin::Dark => "Dark (slate-950)",
            Skin::Light => "Light (Daylight Booth)",
            Skin::RescueAmber => "Rescue Amber",
            Skin::BaroqueGold => "Baroque Velvet & Gold",
            Skin::RobotCircuit => "Robot Circuit & Gears",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SettingsTab {
    Appearance,
    Sources,
    Targets,
    Safety,
    Llm,
    About,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HelpTab {
    GettingStarted,
    Functions,
    Usage,
    Tips,
    Pitfalls,
    Planned,
    Docs,
    Licenses,
    About,
}

impl HelpTab {
    pub fn all() -> &'static [HelpTab] {
        &[
            HelpTab::GettingStarted,
            HelpTab::Functions,
            HelpTab::Usage,
            HelpTab::Tips,
            HelpTab::Pitfalls,
            HelpTab::Planned,
            HelpTab::Docs,
            HelpTab::Licenses,
            HelpTab::About,
        ]
    }

    pub fn label(&self) -> &'static str {
        match self {
            HelpTab::GettingStarted => "Get Started",
            HelpTab::Functions => "Functions",
            HelpTab::Usage => "Usage (GUI, CLI & MCP)",
            HelpTab::Tips => "Tips & Tricks",
            HelpTab::Pitfalls => "Pitfalls & Safety",
            HelpTab::Planned => "Planned Extensions",
            HelpTab::Docs => "Project Files & Docs",
            HelpTab::Licenses => "Licenses & Notices",
            HelpTab::About => "About LifeboatCraft",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmConfig {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub tools_on: bool,
    pub transcripts_on: bool,
}

impl Default for LlmConfig {
    fn default() -> Self {
        LlmConfig {
            // No blind defaults: empty model until discovery picks an installed one.
            provider: "ollama".to_string(),
            base_url: "http://127.0.0.1:11434".to_string(),
            model: String::new(),
            tools_on: true,
            transcripts_on: true,
        }
    }
}

fn config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|p| p.join("lifeboatcraft"))
}

fn load_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    let path = match config_dir() {
        Some(d) => d.join(name),
        None => return T::default(),
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(_) => return T::default(),
    };
    serde_json::from_str(&text).unwrap_or_default()
}

fn save_json<T: Serialize>(name: &str, value: &T) {
    let dir = match config_dir() {
        Some(d) => d,
        None => return,
    };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    if let Ok(text) = serde_json::to_string_pretty(value) {
        let _ = std::fs::write(dir.join(name), text);
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiPrefs {
    pub skin: Skin,
    pub zoom: f32,
    pub cushion: f32,
    pub page: Page,
}

impl Default for UiPrefs {
    fn default() -> Self {
        UiPrefs {
            skin: Skin::Dark,
            zoom: 1.0,
            cushion: 0.7,
            page: Page::Home,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppPrefs {
    pub sources_root: String,
    pub bundle: String,
    pub llm: LlmConfig,
}

pub fn load_ui() -> UiPrefs {
    load_json("ui.json")
}

pub fn save_ui(p: &UiPrefs) {
    save_json("ui.json", p);
}

pub fn load_app() -> AppPrefs {
    load_json("settings.json")
}

pub fn save_app(p: &AppPrefs) {
    save_json("settings.json", p);
}
