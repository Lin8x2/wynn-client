use crate::hardware::Tier;
use crate::manifest::{self, runtime_dir, shared_dir, LauncherState, Manifest};
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine as _;
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncWriteExt;

const MOJANG_VERSION_MANIFEST: &str =
    "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const MOJANG_RESOURCES_BASE: &str = "https://resources.download.minecraft.net";
const FABRIC_META_BASE: &str = "https://meta.fabricmc.net/v2/versions/loader";

#[derive(Debug, Clone, Serialize)]
pub struct InstallProgress {
    pub stage: String,
    pub message: String,
    pub current: usize,
    pub total: usize,
    pub percent: f64,
}

#[derive(Debug, Clone)]
pub struct PreparedLaunch {
    pub java_exe: PathBuf,
    pub java_major: u32,
    pub java_version_str: String,
    pub instance_dir: PathBuf,
    pub assets_dir: PathBuf,
    pub asset_index_id: String,
    pub natives_dir: PathBuf,
    pub version_id: String,
    pub main_class: String,
    pub classpath: Vec<PathBuf>,
    pub extra_jvm_args: Vec<String>,
    pub vanilla_game_args: Vec<String>,
    pub warnings: Vec<String>,
    pub default_apply_log: String,
}

enum HashCheck<'a> {
    None,
    Sha1(&'a str),
    Sha256(&'a str),
    Sha512(&'a str),
}

struct DownloadProgressCtx<'a> {
    app: &'a AppHandle,
    stage: &'a str,
    label: &'a str,
    pct_start: f64,
    pct_end: f64,
}

pub fn make_http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("WynnClientLauncher/0.1.0")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(120))
        .build()
        .context("無法建立下載用 HTTP 用戶端")
}

fn make_large_download_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("WynnClientLauncher/0.1.0")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(600))
        .build()
        .context("無法建立 Java 下載用 HTTP 用戶端")
}

fn emit_progress(
    app: &AppHandle,
    stage: &str,
    message: impl Into<String>,
    current: usize,
    total: usize,
    percent: f64,
) {
    let _ = app.emit(
        "install-progress",
        InstallProgress {
            stage: stage.to_string(),
            message: message.into(),
            current,
            total,
            percent: percent.clamp(0.0, 100.0),
        },
    );
}

pub async fn prepare_game(
    app: &AppHandle,
    client: &reqwest::Client,
    manifest: &Manifest,
    detected_tier: Tier,
    state: &mut LauncherState,
    force_recheck_mods: bool,
) -> Result<PreparedLaunch> {
    let mut warnings = Vec::new();
    let inst_dir = manifest::instance_dir();
    fs::create_dir_all(inst_dir.join("mods"))?;
    fs::create_dir_all(inst_dir.join("logs"))?;

    // 1. 先抓取 Vanilla 版本 JSON，讀出 Mojang 指定的精確 Java 主版本
    let mc_ver = &manifest.minecraft_version;
    emit_progress(app, "vanilla", format!("檢查 Minecraft {mc_ver} 核心資訊..."), 0, 1, 2.0);
    let ver_json = ensure_vanilla_json(client, mc_ver).await?;
    let mojang_java_major = ver_json
        .get("javaVersion")
        .and_then(|j| j.get("majorVersion"))
        .and_then(Value::as_u64)
        .map(|v| v as u32);
    let required_java = manifest.java_major.max(mojang_java_major.unwrap_or(21)).max(8);

    // 2. 完全獨立的內建 Java（不依賴玩家系統有沒有裝 Java，不跳安裝精靈、不改 PATH）
    emit_progress(app, "java", format!("檢查啟動器內建 Java {required_java}..."), 0, 1, 4.0);
    let (java_exe, java_version_str) = ensure_managed_java(app, client, required_java).await?;

    // 3. Vanilla 核心、函式庫與資產檔
    let vanilla = ensure_vanilla_files(app, client, mc_ver, &ver_json).await?;

    // 4. Fabric Loader
    emit_progress(
        app,
        "fabric",
        format!("檢查 Fabric Loader {}...", manifest.fabric_loader_version),
        0,
        1,
        62.0,
    );
    let fabric = ensure_fabric(client, mc_ver, &manifest.fabric_loader_version).await?;

    // 5. Classpath 合併去重（Fabric 放最前面）
    let mut seen_keys = HashSet::new();
    let mut classpath = Vec::new();
    for (key, path) in fabric.libraries {
        if seen_keys.insert(key) {
            classpath.push(path);
        }
    }
    for (key, path) in vanilla.libraries {
        if seen_keys.insert(key) {
            classpath.push(path);
        }
    }
    classpath.push(vanilla.client_jar);

    // 6. 多平台備援同步模組（關閉時停用為 .jar.disabled，不刪除檔案）
    let mod_warnings =
        sync_mods(app, client, manifest, detected_tier, state, force_recheck_mods).await?;
    warnings.extend(mod_warnings);
    let sp_warnings =
        sync_shaderpacks(app, client, manifest, detected_tier, state, force_recheck_mods).await?;
    warnings.extend(sp_warnings);
    let default_stats = apply_default_configs(manifest, state, false)?;
    let default_apply_log = format!(
        "[WynnClientLauncher] [defaults] options_path={} | existed_before={} | options_merge={} | options_written={} | config_written={} | servers_dat_written={} | readback(version={}, lang={}, toggleSprint={})",
        default_stats.options_path.display(),
        default_stats.options_existed_before,
        default_stats.options_merge_count,
        default_stats.options_written,
        default_stats.files_written,
        default_stats.servers_dat_written,
        default_stats.readback_version,
        default_stats.readback_lang,
        default_stats.readback_toggle_sprint,
    );
    emit_progress(
        app,
        "defaults",
        format!(
            "預設設定檢查完成：options_merge={} 筆、寫入 options.txt={} 筆（version={}、lang={}、toggleSprint={}）、config={} 檔",
            default_stats.options_merge_count,
            default_stats.options_written,
            default_stats.readback_version,
            default_stats.readback_lang,
            default_stats.readback_toggle_sprint,
            default_stats.files_written,
        ),
        1,
        1,
        99.5,
    );

    emit_progress(app, "done", "所有檔案已就緒！", 1, 1, 100.0);

    Ok(PreparedLaunch {
        java_exe,
        java_major: required_java,
        java_version_str,
        instance_dir: inst_dir,
        assets_dir: shared_dir().join("assets"),
        asset_index_id: vanilla.asset_index_id,
        natives_dir: vanilla.natives_dir,
        version_id: fabric.version_id,
        main_class: fabric.main_class,
        classpath,
        extra_jvm_args: fabric.jvm_args,
        vanilla_game_args: vanilla.game_args,
        warnings,
        default_apply_log,
    })
}

/// 確保啟動器自有目錄 %APPDATA%\WynnClientLauncher\runtime\java-{major}\ 內具備可用且版本相符的可攜式 Java。
/// 不讀取也不依賴玩家電腦是否自行安裝過 Java，避免環境差異或移除其他程式後無法啟動。
async fn ensure_managed_java(
    app: &AppHandle,
    client: &reqwest::Client,
    required_major: u32,
) -> Result<(PathBuf, String)> {
    let target_dir = runtime_dir().join(format!("java-{required_major}"));

    if let Some(exe) = find_java_bin(&target_dir, 2) {
        let exe_check = exe.clone();
        if let Ok(Some((maj, ver_str))) =
            tokio::task::spawn_blocking(move || probe_java(&exe_check)).await
        {
            if maj == required_major {
                return Ok((exe, ver_str));
            }
        }
        let _ = fs::remove_dir_all(&target_dir);
    }

    let java_client = make_large_download_client()?;
    let temp_zip = runtime_dir().join(format!("java-{required_major}.zip"));
    let mut errors = Vec::new();
    let mut downloaded = false;

    for image_type in ["jre", "jdk"] {
        emit_progress(
            app,
            "java",
            format!("首次啟動：正在準備 Java {required_major}（Adoptium {image_type}）..."),
            0,
            1,
            5.0,
        );
        match resolve_adoptium_package(client, required_major, image_type).await {
            Ok((link, checksum)) => {
                let check = if checksum.is_empty() {
                    HashCheck::None
                } else {
                    HashCheck::Sha256(&checksum)
                };
                let label = format!("正在自動下載 Java {required_major}（免安裝，僅首次需要）");
                let progress = DownloadProgressCtx {
                    app,
                    stage: "java",
                    label: &label,
                    pct_start: 5.0,
                    pct_end: 12.0,
                };
                match download_file_inner(&java_client, &link, &temp_zip, check, Some(progress)).await {
                    Ok(()) => {
                        downloaded = true;
                        break;
                    }
                    Err(e) => errors.push(format!("Adoptium {image_type} 下載失敗：{e:#}")),
                }
            }
            Err(e) => errors.push(format!("Adoptium {image_type} 查詢失敗：{e:#}")),
        }
    }

    if !downloaded {
        emit_progress(
            app,
            "java",
            format!("改從備援來源自動下載 Java {required_major}（Azul Zulu）..."),
            0,
            1,
            5.0,
        );
        match resolve_azul_package(client, required_major).await {
            Ok((link, checksum)) => {
                let check = if checksum.is_empty() {
                    HashCheck::None
                } else {
                    HashCheck::Sha256(&checksum)
                };
                let label = format!("正在自動下載 Java {required_major}（備援來源）");
                let progress = DownloadProgressCtx {
                    app,
                    stage: "java",
                    label: &label,
                    pct_start: 5.0,
                    pct_end: 12.0,
                };
                match download_file_inner(&java_client, &link, &temp_zip, check, Some(progress)).await {
                    Ok(()) => downloaded = true,
                    Err(e) => errors.push(format!("Azul Zulu 下載失敗：{e:#}")),
                }
            }
            Err(e) => errors.push(format!("Azul Zulu 查詢失敗：{e:#}")),
        }
    }

    if !downloaded {
        let _ = fs::remove_file(&temp_zip);
        bail!(
            "無法自動下載 Java {required_major}，請確認網路連線後重試（{}）",
            errors.join("；")
        );
    }

    let _ = fs::remove_dir_all(&target_dir);
    emit_progress(app, "java", format!("正在解壓縮 Java {required_major}..."), 0, 1, 13.0);
    let dest_clone = target_dir.clone();
    let zip_clone = temp_zip.clone();
    let extract_res = tokio::task::spawn_blocking(move || extract_zip_auto(&zip_clone, &dest_clone))
        .await
        .context("解壓執行緒失敗")?;
    let _ = fs::remove_file(&temp_zip);
    extract_res?;

    let java_exe = find_java_bin(&target_dir, 3)
        .ok_or_else(|| anyhow!("Java {required_major} 解壓完成但找不到 bin/javaw.exe 或 bin/java"))?;
    let exe_check = java_exe.clone();
    let Some((actual_major, ver_str)) = tokio::task::spawn_blocking(move || probe_java(&exe_check))
        .await
        .context("驗證 Java 執行緒失敗")?
    else {
        let _ = fs::remove_dir_all(&target_dir);
        bail!("Java {required_major} 解壓後無法執行（{}）", java_exe.display());
    };
    if actual_major != required_major {
        let _ = fs::remove_dir_all(&target_dir);
        bail!("下載到的 Java 版本不符：預期 {required_major}，實際 {ver_str}");
    }

    emit_progress(
        app,
        "java",
        format!("內建 Java {ver_str} 已就緒"),
        1,
        1,
        14.0,
    );
    Ok((java_exe, ver_str))
}

async fn resolve_adoptium_package(
    client: &reqwest::Client,
    major: u32,
    image_type: &str,
) -> Result<(String, String)> {
    let os_name = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "aarch64"
    } else {
        "x64"
    };
    let api_url = format!(
        "https://api.adoptium.net/v3/assets/latest/{major}/hotspot?architecture={arch}&image_type={image_type}&os={os_name}&vendor=eclipse"
    );
    let assets: Vec<Value> = client
        .get(&api_url)
        .send()
        .await?
        .error_for_status()
        .context("Adoptium API 回傳錯誤")?
        .json()
        .await?;
    for asset in assets {
        let Some(pkg) = asset.get("binary").and_then(|b| b.get("package")) else {
            continue;
        };
        let pkg_name = pkg.get("name").and_then(Value::as_str).unwrap_or("");
        if !pkg_name.to_lowercase().ends_with(".zip") {
            continue;
        }
        let Some(link) = pkg.get("link").and_then(Value::as_str) else {
            continue;
        };
        let checksum = pkg.get("checksum").and_then(Value::as_str).unwrap_or("");
        return Ok((link.to_string(), checksum.to_string()));
    }
    bail!("Adoptium 未回傳可用的 {image_type} {major} .zip 壓縮包")
}

async fn resolve_azul_package(client: &reqwest::Client, major: u32) -> Result<(String, String)> {
    let os_name = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm"
    } else {
        "x86"
    };
    let api_url = format!(
        "https://api.azul.com/metadata/v1/zulu/packages/?java_version={major}&os={os_name}&arch={arch}&hw_bitness=64&archive_type=zip&java_package_type=jre&release_status=ga&latest=true&page_size=5"
    );
    let packages: Vec<Value> = client
        .get(&api_url)
        .send()
        .await?
        .error_for_status()
        .context("Azul Zulu API 回傳錯誤")?
        .json()
        .await?;
    for pkg in packages {
        let Some(url) = pkg.get("download_url").and_then(Value::as_str) else {
            continue;
        };
        if !url.to_lowercase().ends_with(".zip") {
            continue;
        }
        let sha256 = pkg
            .get("sha256_hash")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        return Ok((url.to_string(), sha256));
    }
    bail!("Azul Zulu 未回傳可用的 Java {major} .zip")
}

fn find_java_bin(root: &Path, max_depth: usize) -> Option<PathBuf> {
    if cfg!(target_os = "windows") {
        let javaw = root.join("bin").join("javaw.exe");
        if javaw.is_file() {
            return Some(javaw);
        }
        let java_cli = root.join("bin").join("java.exe");
        if java_cli.is_file() {
            return Some(java_cli);
        }
    } else {
        let java = root.join("bin").join("java");
        if java.is_file() {
            return Some(java);
        }
    }
    if max_depth == 0 || !root.is_dir() {
        return None;
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_lowercase();
        if matches!(
            name.as_str(),
            "bin" | "lib" | "legal" | "conf" | "include" | "jmods"
        ) {
            continue;
        }
        if let Some(found) = find_java_bin(&p, max_depth - 1) {
            return Some(found);
        }
    }
    None
}

fn probe_java(java_exe: &Path) -> Option<(u32, String)> {
    if !java_exe.is_file() {
        return None;
    }
    let bin_dir = java_exe.parent()?;
    let cli_java = if cfg!(target_os = "windows") {
        let sibling = bin_dir.join("java.exe");
        if sibling.is_file() {
            sibling
        } else {
            java_exe.to_path_buf()
        }
    } else {
        java_exe.to_path_buf()
    };

    let mut cmd = Command::new(&cli_java);
    cmd.arg("-version");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    if let Some(parsed) = parse_java_version_from_output(&combined) {
        return Some(parsed);
    }

    let release_file = bin_dir.parent()?.join("release");
    let text = fs::read_to_string(release_file).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("JAVA_VERSION=") {
            let ver = rest.trim().trim_matches('"').to_string();
            if let Some(major) = parse_java_major(&ver) {
                return Some((major, ver));
            }
        }
    }
    None
}

fn parse_java_version_from_output(output: &str) -> Option<(u32, String)> {
    let idx = output.find("version \"")?;
    let rest = &output[idx + 9..];
    let end = rest.find('"')?;
    let ver = rest[..end].trim().to_string();
    let major = parse_java_major(&ver)?;
    Some((major, ver))
}

fn parse_java_major(ver: &str) -> Option<u32> {
    let cleaned = ver.trim().trim_start_matches('v');
    let mut parts = cleaned
        .split(|c: char| !c.is_ascii_digit())
        .filter(|s| !s.is_empty());
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 {
        let second: u32 = parts.next()?.parse().ok()?;
        Some(second)
    } else {
        Some(first)
    }
}

async fn ensure_vanilla_json(client: &reqwest::Client, mc_ver: &str) -> Result<Value> {
    let ver_dir = shared_dir().join("versions").join(mc_ver);
    let ver_json_path = ver_dir.join(format!("{mc_ver}.json"));

    if !ver_json_path.exists() {
        let vm: Value = client
            .get(MOJANG_VERSION_MANIFEST)
            .send()
            .await?
            .error_for_status()
            .context("無法取得 Mojang 版本總表")?
            .json()
            .await?;

        let entry = vm
            .get("versions")
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter()
                    .find(|v| v.get("id").and_then(Value::as_str) == Some(mc_ver))
            })
            .ok_or_else(|| anyhow!("Mojang 版本總表中找不到 {mc_ver}"))?;

        let ver_url = entry
            .get("url")
            .and_then(Value::as_str)
            .ok_or_else(|| anyhow!("版本項目缺少 url"))?;
        let ver_sha1 = entry.get("sha1").and_then(Value::as_str).unwrap_or("");
        download_file(
            client,
            ver_url,
            &ver_json_path,
            if ver_sha1.is_empty() {
                HashCheck::None
            } else {
                HashCheck::Sha1(ver_sha1)
            },
        )
        .await?;
    }

    serde_json::from_str(&fs::read_to_string(&ver_json_path)?)
        .context("解析 Vanilla 版本 JSON 失敗")
}

struct VanillaSpec {
    client_jar: PathBuf,
    libraries: Vec<(String, PathBuf)>,
    natives_dir: PathBuf,
    asset_index_id: String,
    game_args: Vec<String>,
}

async fn ensure_vanilla_files(
    app: &AppHandle,
    client: &reqwest::Client,
    mc_ver: &str,
    ver_json: &Value,
) -> Result<VanillaSpec> {
    let ver_dir = shared_dir().join("versions").join(mc_ver);

    let client_dl = ver_json
        .get("downloads")
        .and_then(|d| d.get("client"))
        .ok_or_else(|| anyhow!("版本 JSON 缺少 downloads.client"))?;
    let client_url = client_dl
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("缺少 client url"))?;
    let client_sha1 = client_dl.get("sha1").and_then(Value::as_str).unwrap_or("");
    let client_jar = ver_dir.join(format!("{mc_ver}.jar"));
    if !file_matches_sha1(&client_jar, client_sha1) {
        emit_progress(
            app,
            "vanilla",
            format!("下載 Minecraft {mc_ver} 主程式..."),
            0,
            1,
            16.0,
        );
        download_file(client, client_url, &client_jar, HashCheck::Sha1(client_sha1)).await?;
    }

    let libs_root = shared_dir().join("libraries");
    let natives_dir = shared_dir().join("natives").join(mc_ver);
    fs::create_dir_all(&natives_dir)?;

    let mut lib_entries: Vec<(String, PathBuf)> = Vec::new();
    let mut lib_downloads: Vec<(String, String, PathBuf)> = Vec::new();
    let mut native_jars: Vec<PathBuf> = Vec::new();

    if let Some(libs) = ver_json.get("libraries").and_then(Value::as_array) {
        for lib in libs {
            if !rules_allow(lib.get("rules"), false) {
                continue;
            }
            let name = lib.get("name").and_then(Value::as_str).unwrap_or("");
            let key = maven_dedup_key(name);

            if let Some(art) = lib.get("downloads").and_then(|d| d.get("artifact")) {
                if let (Some(path_str), Some(url)) = (
                    art.get("path").and_then(Value::as_str),
                    art.get("url").and_then(Value::as_str),
                ) {
                    let sha1 = art
                        .get("sha1")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let dest = libs_root.join(path_str);
                    if !file_matches_sha1(&dest, &sha1) {
                        lib_downloads.push((url.to_string(), sha1, dest.clone()));
                    }
                    if key.contains("natives-") || path_str.contains("natives-") {
                        native_jars.push(dest.clone());
                    }
                    lib_entries.push((key, dest));
                }
            }
        }
    }

    let total_libs = lib_downloads.len();
    if total_libs > 0 {
        emit_progress(
            app,
            "vanilla",
            format!("下載遊戲函式庫 (0/{total_libs})..."),
            0,
            total_libs,
            20.0,
        );
        let done = Arc::new(AtomicUsize::new(0));
        let results: Vec<Result<()>> = futures_util::stream::iter(lib_downloads)
            .map(|(url, sha1, dest)| {
                let c = client.clone();
                let d = Arc::clone(&done);
                let a = app.clone();
                async move {
                    let check = if sha1.is_empty() {
                        HashCheck::None
                    } else {
                        HashCheck::Sha1(&sha1)
                    };
                    download_file(&c, &url, &dest, check).await?;
                    let cur = d.fetch_add(1, Ordering::Relaxed) + 1;
                    if cur % 5 == 0 || cur == total_libs {
                        let pct = 20.0 + (cur as f64 / total_libs as f64) * 18.0;
                        emit_progress(
                            &a,
                            "vanilla",
                            format!("下載遊戲函式庫 ({cur}/{total_libs})..."),
                            cur,
                            total_libs,
                            pct,
                        );
                    }
                    Ok(())
                }
            })
            .buffer_unordered(8)
            .collect()
            .await;
        for r in results {
            r?;
        }
    }

    if !native_jars.is_empty() {
        let ndir = natives_dir.clone();
        tokio::task::spawn_blocking(move || {
            for jar in native_jars {
                let _ = extract_natives(&jar, &ndir);
            }
        })
        .await?;
    }

    let ai = ver_json
        .get("assetIndex")
        .ok_or_else(|| anyhow!("版本 JSON 缺少 assetIndex"))?;
    let ai_id = ai
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("缺少 assetIndex.id"))?
        .to_string();
    let ai_url = ai
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("缺少 assetIndex.url"))?;
    let ai_sha1 = ai.get("sha1").and_then(Value::as_str).unwrap_or("");

    let assets_dir = shared_dir().join("assets");
    let ai_path = assets_dir.join("indexes").join(format!("{ai_id}.json"));
    if !file_matches_sha1(&ai_path, ai_sha1) {
        download_file(client, ai_url, &ai_path, HashCheck::Sha1(ai_sha1)).await?;
    }

    let ai_json: Value = serde_json::from_str(&fs::read_to_string(&ai_path)?)?;
    let mut asset_tasks: Vec<(String, String, PathBuf)> = Vec::new();
    if let Some(objects) = ai_json.get("objects").and_then(Value::as_object) {
        for obj in objects.values() {
            let Some(hash) = obj.get("hash").and_then(Value::as_str) else {
                continue;
            };
            if hash.len() < 2 {
                continue;
            }
            let size = obj.get("size").and_then(Value::as_u64).unwrap_or(0);
            let prefix = &hash[..2];
            let dest = assets_dir.join("objects").join(prefix).join(hash);
            let exists_ok = dest
                .metadata()
                .map(|m| size == 0 || m.len() == size)
                .unwrap_or(false);
            if !exists_ok {
                let url = format!("{MOJANG_RESOURCES_BASE}/{prefix}/{hash}");
                asset_tasks.push((url, hash.to_string(), dest));
            }
        }
    }

    let total_assets = asset_tasks.len();
    if total_assets > 0 {
        emit_progress(
            app,
            "assets",
            format!("下載音效與貼圖資源 (0/{total_assets})..."),
            0,
            total_assets,
            39.0,
        );
        let done = Arc::new(AtomicUsize::new(0));
        let results: Vec<Result<()>> = futures_util::stream::iter(asset_tasks)
            .map(|(url, sha1, dest)| {
                let c = client.clone();
                let d = Arc::clone(&done);
                let a = app.clone();
                async move {
                    download_file(&c, &url, &dest, HashCheck::Sha1(&sha1)).await?;
                    let cur = d.fetch_add(1, Ordering::Relaxed) + 1;
                    if cur % 25 == 0 || cur == total_assets {
                        let pct = 39.0 + (cur as f64 / total_assets as f64) * 22.0;
                        emit_progress(
                            &a,
                            "assets",
                            format!("下載音效與貼圖資源 ({cur}/{total_assets})..."),
                            cur,
                            total_assets,
                            pct,
                        );
                    }
                    Ok(())
                }
            })
            .buffer_unordered(16)
            .collect()
            .await;
        for r in results {
            r?;
        }
    }

    let mut game_args = Vec::new();
    if let Some(arr) = ver_json
        .get("arguments")
        .and_then(|a| a.get("game"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                game_args.push(s.to_string());
            } else if let Some(obj) = item.as_object() {
                if !rules_allow(obj.get("rules"), true) {
                    continue;
                }
                match obj.get("value") {
                    Some(Value::String(s)) => game_args.push(s.clone()),
                    Some(Value::Array(vs)) => {
                        for v in vs {
                            if let Some(s) = v.as_str() {
                                game_args.push(s.to_string());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(VanillaSpec {
        client_jar,
        libraries: lib_entries,
        natives_dir,
        asset_index_id: ai_id,
        game_args,
    })
}

struct FabricSpec {
    version_id: String,
    main_class: String,
    jvm_args: Vec<String>,
    libraries: Vec<(String, PathBuf)>,
}

async fn ensure_fabric(
    client: &reqwest::Client,
    mc_ver: &str,
    loader_ver: &str,
) -> Result<FabricSpec> {
    let ver_id = format!("fabric-loader-{loader_ver}-{mc_ver}");
    let json_path = shared_dir()
        .join("versions")
        .join(&ver_id)
        .join(format!("{ver_id}.json"));

    if !json_path.exists() {
        let url = format!("{FABRIC_META_BASE}/{mc_ver}/{loader_ver}/profile/json");
        download_file(client, &url, &json_path, HashCheck::None)
            .await
            .with_context(|| format!("下載 Fabric {loader_ver} profile 失敗（MC {mc_ver}）"))?;
    }

    let profile: Value = serde_json::from_str(&fs::read_to_string(&json_path)?)?;
    let main_class = profile
        .get("mainClass")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Fabric profile 缺少 mainClass"))?
        .to_string();

    let mut jvm_args = Vec::new();
    if let Some(arr) = profile
        .get("arguments")
        .and_then(|a| a.get("jvm"))
        .and_then(Value::as_array)
    {
        for item in arr {
            if let Some(s) = item.as_str() {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    jvm_args.push(trimmed.to_string());
                }
            }
        }
    }

    let libs_root = shared_dir().join("libraries");
    let mut libraries = Vec::new();
    if let Some(arr) = profile.get("libraries").and_then(Value::as_array) {
        for lib in arr {
            let Some(coord) = lib.get("name").and_then(Value::as_str) else {
                continue;
            };
            let base_url = lib
                .get("url")
                .and_then(Value::as_str)
                .unwrap_or("https://maven.fabricmc.net/")
                .trim_end_matches('/');
            let rel_path = maven_to_path(coord)?;
            let url = format!("{base_url}/{rel_path}");
            let dest = libs_root.join(&rel_path);
            if !dest.exists() {
                download_file(client, &url, &dest, HashCheck::None).await?;
            }
            libraries.push((maven_dedup_key(coord), dest));
        }
    }

    Ok(FabricSpec {
        version_id: ver_id,
        main_class,
        jvm_args,
        libraries,
    })
}

fn file_matches_target(path: &Path, sha512: &str, sha1: &str, force_recheck: bool) -> bool {
    if !sha512.is_empty() {
        file_matches_sha512(path, sha512)
    } else if !sha1.is_empty() {
        file_matches_sha1(path, sha1)
    } else {
        !force_recheck
    }
}

fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = File::create(&tmp)
            .with_context(|| format!("無法建立暫存檔：{}", tmp.display()))?;
        f.write_all(bytes)
            .with_context(|| format!("無法寫入暫存檔：{}", tmp.display()))?;
        f.sync_all()
            .with_context(|| format!("無法落盤暫存檔：{}", tmp.display()))?;
    }
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    fs::rename(&tmp, path)
        .with_context(|| format!("無法寫入設定檔：{}", path.display()))?;
    Ok(())
}

fn write_atomic_utf8(path: &Path, content: &str) -> Result<()> {
    write_atomic_bytes(path, content.as_bytes())
}

fn is_safe_config_relpath(raw: &str) -> Option<String> {
    let norm = raw.trim().replace('\\', "/");
    if !norm.starts_with("config/") || norm.len() <= "config/".len() {
        return None;
    }
    let p = Path::new(&norm);
    for comp in p.components() {
        match comp {
            std::path::Component::Normal(_) => {}
            _ => return None,
        }
    }
    Some(norm)
}

pub struct DefaultApplyStats {
    pub options_path: PathBuf,
    pub options_existed_before: bool,
    pub options_merge_count: usize,
    pub options_written: usize,
    pub files_written: usize,
    pub servers_dat_written: bool,
    pub readback_version: String,
    pub readback_lang: String,
    pub readback_toggle_sprint: String,
}

impl DefaultApplyStats {
    pub fn total(&self) -> usize {
        self.options_written + self.files_written + usize::from(self.servers_dat_written)
    }
}

fn split_option_line(raw_line: &str) -> Option<(&str, &str)> {
    let trimmed = raw_line.strip_suffix('\r').unwrap_or(raw_line);
    if trimmed.starts_with("key_") {
        trimmed.rsplit_once(':')
    } else {
        trimmed.split_once(':')
    }
}

pub fn read_options_summary(options_path: &Path) -> (String, String, String) {
    let Ok(raw) = fs::read_to_string(options_path) else {
        return ("<missing>".into(), "<missing>".into(), "<missing>".into());
    };
    let mut ver = "<unset>".to_string();
    let mut lang = "<unset>".to_string();
    let mut sprint = "<unset>".to_string();
    for line in raw.lines() {
        if let Some((k, v)) = split_option_line(line) {
            match k.trim() {
                "version" => ver = v.to_string(),
                "lang" => lang = v.to_string(),
                "toggleSprint" => sprint = v.to_string(),
                _ => {}
            }
        }
    }
    (ver, lang, sprint)
}

pub fn apply_default_configs(
    manifest: &Manifest,
    state: &mut LauncherState,
    force_reset: bool,
) -> Result<DefaultApplyStats> {
    let inst_dir = manifest::instance_dir();
    fs::create_dir_all(&inst_dir)?;
    let mut applied_options_count = 0usize;
    let mut applied_files_count = 0usize;
    let mut servers_dat_written = false;

    // 1. 合併 options.txt
    let options_path = inst_dir.join("options.txt");
    let options_existed = options_path.is_file();
    if !manifest.default_configs.options_merge.is_empty() {
        if !options_existed {
            // 若目標 options.txt 不存在（全新安裝或玩家手動刪除），忽略舊紀錄重新套用全部預設鍵
            state.applied_default_options.clear();
        }
        let existing_raw = if options_existed {
            fs::read_to_string(&options_path).unwrap_or_default()
        } else {
            String::new()
        };

        let mut lines: Vec<(Option<String>, String)> = Vec::new();
        let mut key_to_idx: HashMap<String, usize> = HashMap::new();
        for raw_line in existing_raw.lines() {
            let clean_line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            if let Some((k, v)) = split_option_line(clean_line) {
                let key = k.trim().to_string();
                if !key.is_empty() {
                    let idx = lines.len();
                    key_to_idx.insert(key.clone(), idx);
                    lines.push((Some(key), v.to_string()));
                    continue;
                }
            }
            lines.push((None, clean_line.to_string()));
        }

        let mut options_changed = false;
        for (key, val) in &manifest.default_configs.options_merge {
            if force_reset {
                if let Some(&idx) = key_to_idx.get(key) {
                    if lines[idx].1 != *val {
                        lines[idx].1 = val.clone();
                        options_changed = true;
                    }
                } else {
                    let idx = lines.len();
                    key_to_idx.insert(key.clone(), idx);
                    lines.push((Some(key.clone()), val.clone()));
                    options_changed = true;
                }
                state.applied_default_options.insert(key.clone());
                applied_options_count += 1;
            } else if key_to_idx.contains_key(key) {
                state.applied_default_options.insert(key.clone());
            } else if !state.applied_default_options.contains(key) {
                let idx = lines.len();
                key_to_idx.insert(key.clone(), idx);
                lines.push((Some(key.clone()), val.clone()));
                state.applied_default_options.insert(key.clone());
                options_changed = true;
                applied_options_count += 1;
            }
        }

        if options_changed || (force_reset && !options_path.exists()) {
            if force_reset && options_path.is_file() {
                let bak = inst_dir.join("options.txt.bak");
                let _ = fs::copy(&options_path, &bak);
            }
            // 確保 version 行永遠排在第一行，避免 Minecraft 誤判為舊版觸發 LWJGL2 DataFixer 失敗
            let mut out_lines: Vec<String> = Vec::with_capacity(lines.len());
            if let Some(&ver_idx) = key_to_idx.get("version") {
                if let Some((Some(k), v)) = lines.get(ver_idx) {
                    out_lines.push(format!("{k}:{v}"));
                }
            }
            for (idx, (k, v)) in lines.into_iter().enumerate() {
                if key_to_idx.get("version").copied() == Some(idx) {
                    continue;
                }
                match k {
                    Some(key) => out_lines.push(format!("{key}:{v}")),
                    None => out_lines.push(v),
                }
            }
            let mut body = out_lines.join("\n");
            if !body.is_empty() {
                body.push('\n');
            }
            write_atomic_utf8(&options_path, &body)?;
        }
    }

    // 2. 寫入 config/ 底下安全設定檔
    for file in &manifest.default_configs.files {
        let Some(rel_norm) = is_safe_config_relpath(&file.path) else {
            continue;
        };
        let target = inst_dir.join(&rel_norm);
        if force_reset {
            if target.is_file() {
                let bak = PathBuf::from(format!("{}.bak", target.display()));
                let _ = fs::copy(&target, &bak);
            }
            write_atomic_utf8(&target, &file.content)?;
            state.applied_default_files.insert(rel_norm);
            applied_files_count += 1;
        } else if target.exists() {
            state.applied_default_files.insert(rel_norm);
        } else {
            // 只要目標檔案在磁碟上不存在，就忽略 applied_default_files 直接建立
            write_atomic_utf8(&target, &file.content)?;
            state.applied_default_files.insert(rel_norm);
            applied_files_count += 1;
        }
    }

    // 3. 寫入 servers.dat（預設同意 Wynncraft 伺服器資源包）
    if !manifest.default_configs.servers_dat_b64.is_empty() {
        let servers_path = inst_dir.join("servers.dat");
        let should_write = force_reset || !servers_path.exists();
        if should_write {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(manifest.default_configs.servers_dat_b64.trim())
                .context("預設 servers.dat base64 解碼失敗")?;
            if force_reset && servers_path.is_file() {
                let bak = inst_dir.join("servers.dat.bak");
                let _ = fs::copy(&servers_path, &bak);
            }
            write_atomic_bytes(&servers_path, &bytes)?;
            servers_dat_written = true;
        }
    }

    let (readback_version, readback_lang, readback_toggle_sprint) =
        read_options_summary(&options_path);
    eprintln!(
        "[defaults] force_reset={} | existed_before={} | options_merge={} | options_keys_written={} | config_files_written={} | servers_dat_written={} | readback(version={}, lang={}, toggleSprint={}) | options_path={}",
        force_reset,
        options_existed,
        manifest.default_configs.options_merge.len(),
        applied_options_count,
        applied_files_count,
        servers_dat_written,
        readback_version,
        readback_lang,
        readback_toggle_sprint,
        options_path.display()
    );
    manifest::save_state(state)?;
    Ok(DefaultApplyStats {
        options_path,
        options_existed_before: options_existed,
        options_merge_count: manifest.default_configs.options_merge.len(),
        options_written: applied_options_count,
        files_written: applied_files_count,
        servers_dat_written,
        readback_version,
        readback_lang,
        readback_toggle_sprint,
    })
}

async fn sync_shaderpacks(
    app: &AppHandle,
    client: &reqwest::Client,
    manifest: &Manifest,
    detected_tier: Tier,
    state: &LauncherState,
    force_recheck: bool,
) -> Result<Vec<String>> {
    let mut warnings = Vec::new();
    if manifest.shaderpacks.is_empty() {
        return Ok(warnings);
    }
    let sp_dir = manifest::instance_dir().join("shaderpacks");
    fs::create_dir_all(&sp_dir)?;

    let (_tier, targets) = manifest::resolve_target_mods(manifest, detected_tier, state);
    let active_mod_ids: HashSet<&str> = targets.iter().map(|t| t.id).collect();

    for sp in &manifest.shaderpacks {
        let is_needed = sp
            .required_by
            .iter()
            .any(|req| active_mod_ids.contains(req.as_str()));
        let active_path = sp_dir.join(&sp.filename);
        let disabled_path = sp_dir.join(format!("{}.disabled", sp.filename));

        if !is_needed {
            if active_path.is_file() {
                disable_mod_file(&active_path, &sp.filename)?;
            }
            continue;
        }

        if active_path.is_file()
            && file_matches_target(&active_path, &sp.sha512, &sp.sha1, force_recheck)
        {
            continue;
        }
        if disabled_path.is_file()
            && file_matches_target(&disabled_path, &sp.sha512, &sp.sha1, false)
        {
            if active_path.exists() {
                let _ = fs::remove_file(&active_path);
            }
            fs::rename(&disabled_path, &active_path)
                .with_context(|| format!("無法重新啟用光影包：{}", sp.filename))?;
            continue;
        }

        let label = format!(
            "正在下載光影包 {}...",
            if sp.name.is_empty() { &sp.filename } else { &sp.name }
        );
        emit_progress(app, "shaderpacks", &label, 0, 1, 96.0);
        let check = if !sp.sha512.is_empty() {
            HashCheck::Sha512(&sp.sha512)
        } else if !sp.sha1.is_empty() {
            HashCheck::Sha1(&sp.sha1)
        } else {
            HashCheck::None
        };
        let progress = DownloadProgressCtx {
            app,
            stage: "shaderpacks",
            label: &label,
            pct_start: 96.0,
            pct_end: 99.0,
        };
        if let Err(e) = download_file_inner(client, &sp.url, &active_path, check, Some(progress)).await {
            warnings.push(format!("光影包 {} 下載失敗：{e:#}", sp.filename));
        }
    }

    Ok(warnings)
}

fn disable_mod_file(path: &Path, name: &str) -> Result<()> {
    if name.to_lowercase().ends_with(".disabled") {
        return Ok(());
    }
    let Some(parent) = path.parent() else {
        return Ok(());
    };
    let disabled_path = parent.join(format!("{name}.disabled"));
    if disabled_path.exists() {
        let _ = fs::remove_file(&disabled_path);
    }
    fs::rename(path, &disabled_path)
        .with_context(|| format!("無法停用模組（請確認遊戲未在執行）：{name}"))?;
    Ok(())
}

async fn sync_mods(
    app: &AppHandle,
    client: &reqwest::Client,
    manifest: &Manifest,
    detected_tier: Tier,
    state: &mut LauncherState,
    force_recheck: bool,
) -> Result<Vec<String>> {
    let mods_dir = manifest::instance_dir().join("mods");
    fs::create_dir_all(&mods_dir)?;

    let (_active_tier, targets) = manifest::resolve_target_mods(manifest, detected_tier, state);
    let target_filenames: HashSet<String> =
        targets.iter().map(|t| t.filename.to_string()).collect();

    // 1. 停用衝突模組或已關閉的受管模組（改名為 .jar.disabled，不刪除檔案）
    let mut disabled_count = 0usize;
    if let Ok(entries) = fs::read_dir(&mods_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if name.to_lowercase().ends_with(".disabled") {
                continue;
            }
            let is_blacklisted = manifest
                .remove_mods_patterns
                .iter()
                .any(|pat| manifest::matches_wildcard(pat, name));
            let is_removed_managed =
                state.managed_filenames.contains(name) && !target_filenames.contains(name);
            if is_blacklisted || is_removed_managed {
                disable_mod_file(&path, name)?;
                disabled_count += 1;
            }
        }
    }

    let mut warnings = Vec::new();
    let mut new_managed = HashSet::new();
    let total = targets.len().max(1);
    let mut skipped_by_hash = 0usize;
    let mut reenabled_count = 0usize;

    let mut need_download: Vec<(
        String,
        PathBuf,
        Option<PathBuf>,
        Vec<(String, String, String, String)>,
    )> = Vec::new();

    for t in &targets {
        let dest = mods_dir.join(t.filename);
        let disabled_path = mods_dir.join(format!("{}.disabled", t.filename));
        let exists = dest.exists();
        let disabled_exists = disabled_path.exists();

        if exists {
            let matches_existing =
                file_matches_target(&dest, t.sha512, t.sha1, force_recheck);
            if matches_existing {
                if disabled_exists {
                    let _ = fs::remove_file(&disabled_path);
                }
                new_managed.insert(t.filename.to_string());
                skipped_by_hash += 1;
                continue;
            }
        }

        let mut candidates: Vec<(String, String, String, String)> = Vec::new();
        for m in t.mirrors {
            if m.url.starts_with("https://") {
                candidates.push((
                    if m.platform.is_empty() {
                        "mirror".to_string()
                    } else {
                        m.platform.clone()
                    },
                    m.url.clone(),
                    m.sha512.clone(),
                    m.sha1.clone(),
                ));
            }
        }
        if candidates.is_empty() && t.url.starts_with("https://") {
            candidates.push((
                "primary".to_string(),
                t.url.to_string(),
                t.sha512.to_string(),
                t.sha1.to_string(),
            ));
        }

        // 若目標 .jar 不在但先前已停用成 .jar.disabled：雜湊符合（或無下載來源）就直接改名啟用，免重抓
        if !exists && disabled_exists {
            let matches_disabled =
                file_matches_target(&disabled_path, t.sha512, t.sha1, force_recheck);
            if matches_disabled || candidates.is_empty() {
                fs::rename(&disabled_path, &dest)
                    .with_context(|| format!("無法重新啟用模組：{}", t.filename))?;
                new_managed.insert(t.filename.to_string());
                reenabled_count += 1;
                continue;
            }
        }

        if candidates.is_empty() {
            if exists {
                new_managed.insert(t.filename.to_string());
            } else {
                warnings.push(format!("略過尚未設定下載網址的模組：{}", t.filename));
            }
            continue;
        }

        let stale_disabled = if disabled_exists {
            Some(disabled_path)
        } else {
            None
        };
        need_download.push((t.filename.to_string(), dest, stale_disabled, candidates));
    }

    let ready_before_dl = skipped_by_hash + reenabled_count;
    let dl_total = need_download.len();
    if dl_total > 0 {
        emit_progress(
            app,
            "mods",
            format!("同步模組 ({ready_before_dl}/{total})..."),
            ready_before_dl,
            total,
            66.0,
        );
        let done = Arc::new(AtomicUsize::new(0));
        let results: Vec<Result<String>> = futures_util::stream::iter(need_download)
            .map(|(fname, dest, stale_disabled, candidates)| {
                let c = client.clone();
                let d = Arc::clone(&done);
                let a = app.clone();
                async move {
                    let mut last_err = Vec::new();
                    let mut ok = false;
                    for (platform, url, sha512, sha1) in candidates {
                        let check = if !sha512.is_empty() {
                            HashCheck::Sha512(&sha512)
                        } else if !sha1.is_empty() {
                            HashCheck::Sha1(&sha1)
                        } else {
                            HashCheck::None
                        };
                        match download_file(&c, &url, &dest, check).await {
                            Ok(()) => {
                                ok = true;
                                break;
                            }
                            Err(e) => {
                                last_err.push(format!("{platform}: {e:#}"));
                            }
                        }
                    }
                    if !ok {
                        bail!(
                            "下載模組失敗（所有來源皆失敗）：{fname}\n  {}",
                            last_err.join("\n  ")
                        );
                    }
                    if let Some(old_disabled) = stale_disabled {
                        let _ = fs::remove_file(&old_disabled);
                    }
                    let cur = d.fetch_add(1, Ordering::Relaxed) + 1;
                    let completed = ready_before_dl + cur;
                    let pct = 66.0 + (cur as f64 / dl_total as f64) * 30.0;
                    emit_progress(
                        &a,
                        "mods",
                        format!("同步模組 ({completed}/{total})：{fname}"),
                        completed,
                        total,
                        pct,
                    );
                    Ok(fname)
                }
            })
            .buffer_unordered(6)
            .collect()
            .await;

        for r in results {
            new_managed.insert(r?);
        }
    } else {
        emit_progress(
            app,
            "mods",
            format!(
                "模組已全部同步（啟用 {} 個，重新啟用 {reenabled_count} 個，停用 {disabled_count} 個）",
                new_managed.len()
            ),
            total,
            total,
            96.0,
        );
    }

    state.managed_filenames = new_managed;
    manifest::save_state(state)?;
    Ok(warnings)
}

async fn download_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    check: HashCheck<'_>,
) -> Result<()> {
    download_file_inner(client, url, dest, check, None).await
}

async fn download_file_inner(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    check: HashCheck<'_>,
    progress: Option<DownloadProgressCtx<'_>>,
) -> Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = dest.with_extension(format!(
        "{}.part",
        dest.extension().and_then(|s| s.to_str()).unwrap_or("tmp")
    ));

    let resp = client
        .get(url)
        .send()
        .await
        .with_context(|| format!("連線失敗：{url}"))?
        .error_for_status()
        .with_context(|| format!("下載回傳錯誤：{url}"))?;

    let total_bytes = resp.content_length().unwrap_or(0);
    let mut downloaded_bytes: u64 = 0;
    let mut last_emit = Instant::now();

    let mut file = tokio::fs::File::create(&part).await?;
    let mut stream = resp.bytes_stream();

    let mut h1 = Sha1::new();
    let mut h256 = Sha256::new();
    let mut h512 = Sha512::new();

    loop {
        let next = tokio::time::timeout(Duration::from_secs(45), stream.next()).await;
        let Some(chunk) = (match next {
            Ok(item) => item,
            Err(_) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                bail!("下載逾時（超過 45 秒未收到資料）：{url}");
            }
        }) else {
            break;
        };

        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(e).with_context(|| format!("讀取串流失敗：{url}"));
            }
        };
        match check {
            HashCheck::Sha1(_) => h1.update(&bytes),
            HashCheck::Sha256(_) => h256.update(&bytes),
            HashCheck::Sha512(_) => h512.update(&bytes),
            HashCheck::None => {}
        }
        if let Err(e) = file.write_all(&bytes).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e.into());
        }

        downloaded_bytes += bytes.len() as u64;
        if let Some(ref p) = progress {
            if last_emit.elapsed() >= Duration::from_millis(150) {
                last_emit = Instant::now();
                let cur_mb = downloaded_bytes as f64 / (1024.0 * 1024.0);
                if total_bytes > 0 {
                    let ratio = (downloaded_bytes as f64 / total_bytes as f64).clamp(0.0, 1.0);
                    let pct = p.pct_start + ratio * (p.pct_end - p.pct_start);
                    let tot_mb = total_bytes as f64 / (1024.0 * 1024.0);
                    emit_progress(
                        p.app,
                        p.stage,
                        format!("{} ({cur_mb:.1} / {tot_mb:.1} MB)", p.label),
                        downloaded_bytes as usize,
                        total_bytes as usize,
                        pct,
                    );
                } else {
                    emit_progress(
                        p.app,
                        p.stage,
                        format!("{} ({cur_mb:.1} MB)", p.label),
                        downloaded_bytes as usize,
                        0,
                        p.pct_start,
                    );
                }
            }
        }
    }
    file.flush().await?;
    drop(file);

    let hash_ok = match check {
        HashCheck::None => true,
        HashCheck::Sha1(expected) => hex::encode(h1.finalize()).eq_ignore_ascii_case(expected),
        HashCheck::Sha256(expected) => hex::encode(h256.finalize()).eq_ignore_ascii_case(expected),
        HashCheck::Sha512(expected) => hex::encode(h512.finalize()).eq_ignore_ascii_case(expected),
    };
    if !hash_ok {
        let _ = tokio::fs::remove_file(&part).await;
        bail!("檔案雜湊驗證不符：{}", dest.display());
    }

    if dest.exists() {
        let _ = tokio::fs::remove_file(dest).await;
    }
    tokio::fs::rename(&part, dest).await?;
    Ok(())
}

fn file_matches_sha1(path: &Path, expected: &str) -> bool {
    if expected.is_empty() || !path.exists() {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut h = Sha1::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    hex::encode(h.finalize()).eq_ignore_ascii_case(expected)
}

fn file_matches_sha512(path: &Path, expected: &str) -> bool {
    if expected.is_empty() || !path.exists() {
        return false;
    }
    let Ok(mut f) = File::open(path) else {
        return false;
    };
    let mut h = Sha512::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    hex::encode(h.finalize()).eq_ignore_ascii_case(expected)
}

fn extract_zip_auto(zip_path: &Path, dest_dir: &Path) -> Result<()> {
    let file = File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    fs::create_dir_all(dest_dir)?;

    let mut top_dirs = HashSet::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i) {
            if let Some(enclosed) = entry.enclosed_name() {
                if let Some(first) = enclosed.components().next() {
                    top_dirs.insert(first.as_os_str().to_os_string());
                }
            }
        }
    }
    let strip_one = top_dirs.len() == 1;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        let rel: PathBuf = if strip_one {
            enclosed.components().skip(1).collect()
        } else {
            enclosed.to_path_buf()
        };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out_path = dest_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

fn extract_natives(jar_path: &Path, natives_dir: &Path) -> Result<()> {
    let file = File::open(jar_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    let ext = if cfg!(target_os = "windows") {
        ".dll"
    } else if cfg!(target_os = "macos") {
        ".dylib"
    } else {
        ".so"
    };

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(enclosed) = entry.enclosed_name() else {
            continue;
        };
        if entry.is_dir() {
            continue;
        }
        let raw_name = entry.name();
        if raw_name.starts_with("META-INF/") || !raw_name.to_lowercase().ends_with(ext) {
            continue;
        }
        let Some(fname) = enclosed.file_name() else {
            continue;
        };
        let out_path = natives_dir.join(fname);
        if !out_path.exists() {
            let mut out = File::create(&out_path)?;
            io::copy(&mut entry, &mut out)?;
        }
    }
    Ok(())
}

fn rules_allow(rules: Option<&Value>, skip_feature_rules: bool) -> bool {
    let Some(arr) = rules.and_then(Value::as_array) else {
        return true;
    };
    if arr.is_empty() {
        return true;
    }

    let current_os = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };

    let mut allowed = false;
    for rule in arr {
        if skip_feature_rules && rule.get("features").is_some() {
            return false;
        }
        let action = rule.get("action").and_then(Value::as_str).unwrap_or("allow");
        let os_ok = match rule.get("os").and_then(Value::as_object) {
            None => true,
            Some(os) => {
                let name_ok = os
                    .get("name")
                    .and_then(Value::as_str)
                    .map(|n| n == current_os)
                    .unwrap_or(true);
                let arch_ok = os
                    .get("arch")
                    .and_then(Value::as_str)
                    .map(|a| match a {
                        "x86" => cfg!(target_arch = "x86"),
                        "arm64" => cfg!(target_arch = "aarch64"),
                        _ => cfg!(target_arch = "x86_64"),
                    })
                    .unwrap_or(true);
                name_ok && arch_ok
            }
        };
        if os_ok {
            allowed = action == "allow";
        }
    }
    allowed
}

fn maven_dedup_key(coord: &str) -> String {
    let clean = coord.split('@').next().unwrap_or(coord);
    let parts: Vec<&str> = clean.split(':').collect();
    let group = parts.first().copied().unwrap_or("");
    let artifact = parts.get(1).copied().unwrap_or("");
    let classifier = parts.get(3).copied().unwrap_or("");
    format!("{group}:{artifact}:{classifier}")
}

fn maven_to_path(coord: &str) -> Result<String> {
    let (base, ext) = match coord.split_once('@') {
        Some((b, e)) => (b, e),
        None => (coord, "jar"),
    };
    let parts: Vec<&str> = base.split(':').collect();
    if parts.len() < 3 {
        bail!("無效的 Maven 座標：{coord}");
    }
    let group_path = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = parts.get(3).copied();
    let filename = match classifier {
        Some(c) if !c.is_empty() => format!("{artifact}-{version}-{c}.{ext}"),
        _ => format!("{artifact}-{version}.{ext}"),
    };
    Ok(format!("{group_path}/{artifact}/{version}/{filename}"))
}

#[allow(dead_code)]
pub fn count_enabled_optional(
    manifest: &Manifest,
    detected_tier: Tier,
    state: &LauncherState,
) -> HashMap<String, bool> {
    let (_tier, targets) = manifest::resolve_target_mods(manifest, detected_tier, state);
    let active: HashSet<&str> = targets.into_iter().map(|t| t.id).collect();
    manifest
        .optional_mods
        .iter()
        .map(|m| (m.id.clone(), active.contains(m.id.as_str())))
        .collect()
}