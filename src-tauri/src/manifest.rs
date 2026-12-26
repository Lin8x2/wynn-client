use crate::hardware::Tier;
use anyhow::{anyhow, Context, Result};
use directories::BaseDirs;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::PathBuf;

/// 之後託管到 GitHub Pages 或靜態網址時填入 https://.../manifest.json
/// 留空時會自動讀取快取或開發目錄的 tools/manifest.draft.json
const REMOTE_MANIFEST_URL: &str = "https://Lin8x2.github.io/wynn-client/manifest.json";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct DownloadMirror {
    #[serde(default)]
    pub platform: String,
    pub url: String,
    #[serde(default)]
    pub sha512: String,
    #[serde(default)]
    pub sha1: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Manifest {
    #[serde(default)]
    pub manifest_version: u32,
    pub pack_version: String,
    pub minecraft_version: String,
    pub fabric_loader_version: String,
    pub java_major: u32,
    #[serde(default)]
    pub java_component: Option<String>,
    #[serde(default)]
    pub auto_join_server: Option<String>,
    #[serde(default)]
    pub remove_mods_patterns: Vec<String>,
    #[serde(default)]
    pub default_configs: DefaultConfigs,
    #[serde(default)]
    pub shaderpacks: Vec<Shaderpack>,
    #[serde(default)]
    pub core_mods: Vec<CoreMod>,
    #[serde(default)]
    pub optional_mods: Vec<OptionalMod>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CoreMod {
    pub id: String,
    pub filename: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha512: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub mirrors: Vec<DownloadMirror>,
    #[serde(default)]
    pub modrinth_url: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub icon_url: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct OptionalMod {
    pub id: String,
    pub name: String,
    pub category: String,
    pub summary: String,
    pub description: String,
    pub performance_impact: String, // "low" | "medium" | "high"
    pub recommended_min_tier: Tier,
    #[serde(default)]
    pub default_enabled_in: Vec<Tier>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub requires: Vec<String>,
    #[serde(default)]
    pub conflicts_with: Vec<String>,
    #[serde(default)]
    pub note: String,
    pub filename: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub sha512: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub mirrors: Vec<DownloadMirror>,
    #[serde(default)]
    pub modrinth_url: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub icon_url: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DefaultConfigFile {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct DefaultConfigs {
    #[serde(default)]
    pub options_merge: BTreeMap<String, String>,
    #[serde(default)]
    pub files: Vec<DefaultConfigFile>,
    #[serde(default)]
    pub servers_dat_b64: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Shaderpack {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub filename: String,
    pub url: String,
    #[serde(default)]
    pub sha512: String,
    #[serde(default)]
    pub sha1: String,
    #[serde(default)]
    pub required_by: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LauncherState {
    pub selected_tier: Option<Tier>,
    #[serde(default)]
    pub custom_ram_mb: Option<u64>,
    #[serde(default = "default_true")]
    pub auto_join: bool,
    #[serde(default)]
    pub user_enabled_ids: HashSet<String>,
    #[serde(default)]
    pub user_disabled_ids: HashSet<String>,
    #[serde(default)]
    pub applied_default_options: HashSet<String>,
    #[serde(default)]
    pub applied_default_files: HashSet<String>,
    #[serde(default)]
    pub managed_filenames: HashSet<String>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            selected_tier: None,
            custom_ram_mb: None,
            auto_join: true,
            user_enabled_ids: HashSet::new(),
            user_disabled_ids: HashSet::new(),
            applied_default_options: HashSet::new(),
            applied_default_files: HashSet::new(),
            managed_filenames: HashSet::new(),
        }
    }
}

pub struct ModTarget<'a> {
    pub id: &'a str,
    pub filename: &'a str,
    pub url: &'a str,
    pub sha512: &'a str,
    pub sha1: &'a str,
    pub mirrors: &'a [DownloadMirror],
}

pub fn data_dir() -> PathBuf {
    BaseDirs::new()
        .map(|b| b.data_dir().join("WynnClientLauncher"))
        .unwrap_or_else(|| PathBuf::from("WynnClientLauncher"))
}

pub fn instance_dir() -> PathBuf {
    data_dir().join("instance")
}

pub fn shared_dir() -> PathBuf {
    data_dir().join("shared")
}

pub fn runtime_dir() -> PathBuf {
    data_dir().join("runtime")
}

pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

pub fn cache_manifest_path() -> PathBuf {
    data_dir().join("manifest.cache.json")
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

pub fn load_state() -> LauncherState {
    let path = state_path();
    let Ok(raw) = fs::read_to_string(&path) else {
        return LauncherState::default();
    };
    serde_json::from_str(strip_bom(&raw)).unwrap_or_default()
}

pub fn save_state(state: &LauncherState) -> Result<()> {
    let path = state_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_string_pretty(state)?;
    fs::write(&path, json).context("無法儲存 state.json")?;
    Ok(())
}

/// 優先順序：遠端 manifest → %APPDATA% 覆蓋檔 → 本機快取 → 開發目錄 tools/manifest.draft.json
pub async fn load_manifest(client: &reqwest::Client) -> Result<(Manifest, String)> {
    if REMOTE_MANIFEST_URL.starts_with("https://") {
        if let Ok(resp) = client.get(REMOTE_MANIFEST_URL).send().await {
            if let Ok(ok_resp) = resp.error_for_status() {
                if let Ok(text) = ok_resp.text().await {
                    if let Ok(parsed) = serde_json::from_str::<Manifest>(strip_bom(&text)) {
                        let cache = cache_manifest_path();
                        if let Some(parent) = cache.parent() {
                            let _ = fs::create_dir_all(parent);
                        }
                        let _ = fs::write(&cache, &text);
                        return Ok((parsed, "remote".to_string()));
                    }
                }
            }
        }
    }

    let local_override = data_dir().join("manifest.json");
    if let Ok(text) = fs::read_to_string(&local_override) {
        let parsed: Manifest = serde_json::from_str(strip_bom(&text))
            .context("無法解析 %APPDATA%/WynnClientLauncher/manifest.json")?;
        return Ok((parsed, "local-override".to_string()));
    }

    let cache = cache_manifest_path();
    if let Ok(text) = fs::read_to_string(&cache) {
        if let Ok(parsed) = serde_json::from_str::<Manifest>(strip_bom(&text)) {
            return Ok((parsed, "cache".to_string()));
        }
    }

    let draft_candidates = [
        PathBuf::from("../tools/manifest.draft.json"),
        PathBuf::from("tools/manifest.draft.json"),
    ];
    for candidate in draft_candidates {
        if let Ok(text) = fs::read_to_string(&candidate) {
            let parsed: Manifest = serde_json::from_str(strip_bom(&text))
                .with_context(|| format!("解析草稿清單失敗：{}", candidate.display()))?;
            return Ok((parsed, "local-draft".to_string()));
        }
    }

    Err(anyhow!(
        "找不到 manifest.json。請先執行 python tools/build_manifest.py，或設定 REMOTE_MANIFEST_URL。"
    ))
}

pub fn resolve_target_mods<'a>(
    manifest: &'a Manifest,
    detected_tier: Tier,
    state: &LauncherState,
) -> (Tier, Vec<ModTarget<'a>>) {
    let active_tier = state.selected_tier.unwrap_or(detected_tier);
    let optional_map: HashMap<&str, &OptionalMod> = manifest
        .optional_mods
        .iter()
        .map(|m| (m.id.as_str(), m))
        .collect();

    let mut enabled: HashSet<&str> = HashSet::new();
    for opt in &manifest.optional_mods {
        let is_default = opt.default_enabled_in.contains(&active_tier);
        let user_on = state.user_enabled_ids.contains(&opt.id);
        let user_off = state.user_disabled_ids.contains(&opt.id);
        if (is_default && !user_off) || user_on {
            enabled.insert(opt.id.as_str());
        }
    }

    // 遞迴補齊 requires 前置函式庫（例如 AmbientSounds 自動帶入 CreativeCore）
    let mut stack: Vec<&str> = enabled.iter().copied().collect();
    while let Some(id) = stack.pop() {
        if let Some(opt) = optional_map.get(id) {
            for req in &opt.requires {
                if optional_map.contains_key(req.as_str()) && enabled.insert(req.as_str()) {
                    stack.push(req.as_str());
                }
            }
        }
    }

    let mut targets = Vec::new();
    for c in &manifest.core_mods {
        targets.push(ModTarget {
            id: c.id.as_str(),
            filename: c.filename.as_str(),
            url: c.url.as_str(),
            sha512: c.sha512.as_str(),
            sha1: c.sha1.as_str(),
            mirrors: &c.mirrors,
        });
    }
    for opt in &manifest.optional_mods {
        if enabled.contains(opt.id.as_str()) {
            targets.push(ModTarget {
                id: opt.id.as_str(),
                filename: opt.filename.as_str(),
                url: opt.url.as_str(),
                sha512: opt.sha512.as_str(),
                sha1: opt.sha1.as_str(),
                mirrors: &opt.mirrors,
            });
        }
    }
    (active_tier, targets)
}

/// 支援 `*` 與 `?` 的不分大小寫萬用字元比對（用來清除 rpc-*.jar 等衝突模組）
pub fn matches_wildcard(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}