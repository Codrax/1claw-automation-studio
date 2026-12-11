// settings.json in the config dir, 0600 on unix.
// The api key is only kept with "remember me".

use crate::api::{DEFAULT_BASE_URL, KeyKind};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const DEFAULT_SEED: [u8; 3] = [0xC2, 0x18, 0x5B];

#[derive(Serialize, Deserialize, Clone)]
#[serde(default)]
pub struct Settings {
    pub base_url: String,
    pub kind: KeyKind,
    pub dark: bool,
    pub seed: [u8; 3],
    pub remember: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub api_key: String,
    /// agent picked last time something was created
    pub agent_id: String,
    /// poll interval while following a run, ms
    pub poll_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            kind: KeyKind::User,
            dark: true,
            seed: DEFAULT_SEED,
            remember: false,
            api_key: String::new(),
            agent_id: String::new(),
            poll_ms: 1000,
        }
    }
}

pub fn dir() -> Option<PathBuf> {
    directories::ProjectDirs::from("co", "1claw", "automation-studio").map(|d| d.config_dir().to_path_buf())
}

fn write(name: &str, s: &str) {
    let Some(d) = dir() else { return };
    let _ = std::fs::create_dir_all(&d);
    let p = d.join(name);
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        if let Ok(mut f) = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&p) {
            let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
            let _ = f.write_all(s.as_bytes());
        }
    }
    #[cfg(not(unix))]
    let _ = std::fs::write(p, s);
}

impl Settings {
    pub fn load() -> Self {
        dir()
            .and_then(|d| std::fs::read_to_string(d.join("settings.json")).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            write("settings.json", &s);
        }
    }

    pub fn base_url(&self) -> String {
        std::env::var("ONECLAW_BASE_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| self.base_url.trim().to_string())
    }
}
