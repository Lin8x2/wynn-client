use crate::auth::MinecraftSession;
use crate::installer::PreparedLaunch;
use anyhow::{Context, Result};
use serde::Serialize;
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::{AppHandle, Emitter};

#[derive(Debug, Clone, Serialize)]
pub struct GameExitedEvent {
    pub code: Option<i32>,
    pub log_path: String,
}

pub fn spawn_minecraft(
    app: &AppHandle,
    prep: &PreparedLaunch,
    session: &MinecraftSession,
    ram_mb: u64,
    auto_join_server: Option<&str>,
    running_flag: Arc<AtomicBool>,
) -> Result<PathBuf> {
    let sep = if cfg!(target_os = "windows") { ";" } else { ":" };
    let classpath_str = prep
        .classpath
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join(sep);

    let xms_mb = (ram_mb / 2).clamp(512, 2048);

    let mut cmd = Command::new(&prep.java_exe);
    cmd.current_dir(&prep.instance_dir);

    cmd.arg(format!("-Xms{xms_mb}M"))
        .arg(format!("-Xmx{ram_mb}M"))
        .arg("-XX:+UseG1GC")
        .arg("-XX:+ParallelRefProcEnabled")
        .arg("-XX:MaxGCPauseMillis=200")
        .arg("-XX:+UnlockExperimentalVMOptions")
        .arg("-XX:+DisableExplicitGC")
        .arg("-XX:G1NewSizePercent=30")
        .arg("-XX:G1MaxNewSizePercent=40")
        .arg("-XX:G1ReservePercent=20")
        .arg("-XX:G1HeapRegionSize=8M")
        .arg(format!("-Djava.library.path={}", prep.natives_dir.display()))
        .arg("-Dminecraft.launcher.brand=WynnClientLauncher")
        .arg("-Dminecraft.launcher.version=0.1.0");

    for arg in &prep.extra_jvm_args {
        cmd.arg(arg);
    }

    cmd.arg("-cp").arg(&classpath_str).arg(&prep.main_class);

    let replace = |raw: &str| -> String {
        raw.replace("${auth_player_name}", &session.username)
            .replace("${version_name}", &prep.version_id)
            .replace("${game_directory}", &prep.instance_dir.to_string_lossy())
            .replace("${assets_root}", &prep.assets_dir.to_string_lossy())
            .replace("${assets_index_name}", &prep.asset_index_id)
            .replace("${auth_uuid}", &session.uuid)
            .replace("${auth_access_token}", &session.access_token)
            .replace("${clientid}", "")
            .replace("${auth_xuid}", "")
            .replace("${user_type}", "msa")
            .replace("${version_type}", "release")
            .replace("${resolution_width}", "1280")
            .replace("${resolution_height}", "720")
    };

    if prep.vanilla_game_args.is_empty() {
        cmd.args([
            "--username",
            &session.username,
            "--version",
            &prep.version_id,
            "--gameDir",
            &prep.instance_dir.to_string_lossy(),
            "--assetsDir",
            &prep.assets_dir.to_string_lossy(),
            "--assetIndex",
            &prep.asset_index_id,
            "--uuid",
            &session.uuid,
            "--accessToken",
            &session.access_token,
            "--userType",
            "msa",
            "--versionType",
            "release",
        ]);
    } else {
        for raw in &prep.vanilla_game_args {
            cmd.arg(replace(raw));
        }
    }

    if let Some(host) = auto_join_server {
        let trimmed = host.trim();
        if !trimmed.is_empty() {
            cmd.arg("--quickPlayMultiplayer").arg(trimmed);
        }
    }

    let logs_dir = prep.instance_dir.join("logs");
    fs::create_dir_all(&logs_dir)?;
    let log_path = logs_dir.join("launcher-latest.log");
    let mut log_file = File::create(&log_path).context("無法建立 launcher-latest.log")?;
    let _ = writeln!(
        log_file,
        "[WynnClientLauncher] Java={} (version={}, required major={}) | RAM={}M",
        prep.java_exe.display(),
        prep.java_version_str,
        prep.java_major,
        ram_mb
    );
    if !prep.default_apply_log.is_empty() {
        let _ = writeln!(log_file, "{}", prep.default_apply_log);
    }
    let pre_opt_path = prep.instance_dir.join("options.txt");
    let (pre_ver, pre_lang, pre_sprint) = crate::installer::read_options_summary(&pre_opt_path);
    let _ = writeln!(
        log_file,
        "[WynnClientLauncher] [pre-spawn] gameDir={} | options_exists={} | version={} | lang={} | toggleSprint={}",
        prep.instance_dir.display(),
        pre_opt_path.is_file(),
        pre_ver,
        pre_lang,
        pre_sprint
    );
    let err_file = log_file.try_clone()?;

    cmd.stdout(Stdio::from(log_file)).stderr(Stdio::from(err_file));

    let mut child = cmd
        .spawn()
        .with_context(|| format!("無法啟動 Java：{}", prep.java_exe.display()))?;

    let app_clone = app.clone();
    let log_str = log_path.to_string_lossy().into_owned();
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        running_flag.store(false, Ordering::SeqCst);
        let _ = app_clone.emit(
            "game-exited",
            GameExitedEvent {
                code,
                log_path: log_str,
            },
        );
    });

    Ok(log_path)
}