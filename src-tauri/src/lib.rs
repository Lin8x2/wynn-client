mod auth;
mod game;
mod hardware;
mod installer;
mod manifest;

use auth::{MinecraftSession, PublicAccount};
use hardware::{HardwareProfile, Tier};
use manifest::{LauncherState, Manifest};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;

#[derive(Default)]
struct AppState {
    session: Mutex<Option<MinecraftSession>>,
    manifest: Mutex<Option<Manifest>>,
    hardware: Mutex<Option<HardwareProfile>>,
    login_cancel: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    game_running: Arc<AtomicBool>,
}

#[derive(Serialize)]
struct BootstrapData {
    hardware: HardwareProfile,
    manifest: Option<Manifest>,
    manifest_source: String,
    manifest_error: Option<String>,
    launcher_state: LauncherState,
    account: Option<PublicAccount>,
    instance_dir: String,
    game_running: bool,
}

#[derive(Deserialize)]
struct EditableState {
    selected_tier: Option<Tier>,
    custom_ram_mb: Option<u64>,
    auto_join: bool,
    user_enabled_ids: HashSet<String>,
    user_disabled_ids: HashSet<String>,
}

#[derive(Serialize)]
struct LaunchResult {
    warnings: Vec<String>,
    log_path: String,
}

fn ensure_hw(state: &AppState) -> HardwareProfile {
    let mut guard = state.hardware.lock().unwrap();
    if let Some(ref hw) = *guard {
        return hw.clone();
    }
    let hw = hardware::detect_hardware();
    *guard = Some(hw.clone());
    hw
}

#[tauri::command]
fn get_hardware_profile(state: State<'_, AppState>) -> HardwareProfile {
    ensure_hw(&state)
}

#[tauri::command]
async fn get_bootstrap_data(state: State<'_, AppState>) -> Result<BootstrapData, String> {
    let hw = ensure_hw(&state);
    let client = installer::make_http_client().map_err(|e| format!("{e:#}"))?;
    let (manifest_opt, manifest_source, manifest_error) = match manifest::load_manifest(&client).await {
        Ok((m, src)) => {
            *state.manifest.lock().unwrap() = Some(m.clone());
            (Some(m), src, None)
        }
        Err(e) => (None, "none".to_string(), Some(format!("{e:#}"))),
    };

    let account = state
        .session
        .lock()
        .unwrap()
        .as_ref()
        .map(|s| PublicAccount {
            username: s.username.clone(),
            uuid: s.uuid.clone(),
        });

    Ok(BootstrapData {
        hardware: hw,
        manifest: manifest_opt,
        manifest_source,
        manifest_error,
        launcher_state: manifest::load_state(),
        account,
        instance_dir: manifest::instance_dir().to_string_lossy().into_owned(),
        game_running: state.game_running.load(Ordering::SeqCst),
    })
}

#[tauri::command]
async fn refresh_manifest(state: State<'_, AppState>) -> Result<(Manifest, String), String> {
    let client = installer::make_http_client().map_err(|e| format!("{e:#}"))?;
    let (m, src) = manifest::load_manifest(&client)
        .await
        .map_err(|e| format!("{e:#}"))?;
    *state.manifest.lock().unwrap() = Some(m.clone());
    Ok((m, src))
}

#[tauri::command]
fn save_launcher_state(payload: EditableState) -> Result<(), String> {
    let mut current = manifest::load_state();
    current.selected_tier = payload.selected_tier;
    current.custom_ram_mb = payload.custom_ram_mb;
    current.auto_join = payload.auto_join;
    current.user_enabled_ids = payload.user_enabled_ids;
    current.user_disabled_ids = payload.user_disabled_ids;
    manifest::save_state(&current).map_err(|e| format!("{e:#}"))
}

#[tauri::command]
async fn login_microsoft(app: AppHandle, state: State<'_, AppState>) -> Result<PublicAccount, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if let Some(prev_tx) = state.login_cancel.lock().unwrap().replace(tx) {
        let _ = prev_tx.send(());
    }
    let result = auth::login_interactive(&app, rx).await;
    {
        let mut guard = state.login_cancel.lock().unwrap();
        if guard.as_ref().is_some_and(|s| s.is_closed()) {
            guard.take();
        }
    }
    let session = result.map_err(|e| format!("{e:#}"))?;
    let public = PublicAccount {
        username: session.username.clone(),
        uuid: session.uuid.clone(),
    };
    *state.session.lock().unwrap() = Some(session);
    Ok(public)
}

#[tauri::command]
fn cancel_login_microsoft(state: State<'_, AppState>) {
    if let Some(tx) = state.login_cancel.lock().unwrap().take() {
        let _ = tx.send(());
    }
}

#[tauri::command]
async fn try_auto_login(state: State<'_, AppState>) -> Result<Option<PublicAccount>, String> {
    let maybe = auth::try_silent_login()
        .await
        .map_err(|e| format!("{e:#}"))?;
    if let Some(session) = maybe {
        let public = PublicAccount {
            username: session.username.clone(),
            uuid: session.uuid.clone(),
        };
        *state.session.lock().unwrap() = Some(session);
        Ok(Some(public))
    } else {
        Ok(None)
    }
}

#[tauri::command]
fn logout_microsoft(state: State<'_, AppState>) -> Result<(), String> {
    auth::logout().map_err(|e| format!("{e:#}"))?;
    *state.session.lock().unwrap() = None;
    Ok(())
}

#[tauri::command]
async fn launch_game(app: AppHandle, state: State<'_, AppState>) -> Result<LaunchResult, String> {
    if state
        .game_running
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("遊戲正在啟動或執行中，請勿重複開啟。".to_string());
    }

    struct RunningResetGuard {
        flag: Arc<AtomicBool>,
        armed: bool,
    }
    impl Drop for RunningResetGuard {
        fn drop(&mut self) {
            if self.armed {
                self.flag.store(false, Ordering::SeqCst);
            }
        }
    }
    let mut reset_guard = RunningResetGuard {
        flag: Arc::clone(&state.game_running),
        armed: true,
    };

    let session = state
        .session
        .lock()
        .unwrap()
        .clone()
        .ok_or_else(|| "請先登入 Microsoft 帳號".to_string())?;
    let hw = ensure_hw(&state);
    let client = installer::make_http_client().map_err(|e| format!("{e:#}"))?;

    let mf = {
        let cached = state.manifest.lock().unwrap().clone();
        match cached {
            Some(m) => m,
            None => {
                let (m, _) = manifest::load_manifest(&client)
                    .await
                    .map_err(|e| format!("{e:#}"))?;
                *state.manifest.lock().unwrap() = Some(m.clone());
                m
            }
        }
    };

    let mut launcher_state = manifest::load_state();
    let prep = installer::prepare_game(
        &app,
        &client,
        &mf,
        hw.recommended_tier,
        &mut launcher_state,
        false,
    )
    .await
    .map_err(|e| format!("{e:#}"))?;

    let ram_mb = launcher_state.custom_ram_mb.unwrap_or(hw.recommended_ram_mb);
    let auto_join = if launcher_state.auto_join {
        mf.auto_join_server.as_deref()
    } else {
        None
    };

    let log_path = game::spawn_minecraft(
        &app,
        &prep,
        &session,
        ram_mb,
        auto_join,
        Arc::clone(&state.game_running),
    )
    .map_err(|e| format!("{e:#}"))?;

    reset_guard.armed = false;

    Ok(LaunchResult {
        warnings: prep.warnings,
        log_path: log_path.to_string_lossy().into_owned(),
    })
}

#[tauri::command]
async fn repair_instance(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<String>, String> {
    if state.game_running.load(Ordering::SeqCst) {
        return Err("遊戲正在執行中，請先關閉遊戲再進行修復。".to_string());
    }
    let hw = ensure_hw(&state);
    let client = installer::make_http_client().map_err(|e| format!("{e:#}"))?;
    let mf = {
        let cached = state.manifest.lock().unwrap().clone();
        match cached {
            Some(m) => m,
            None => {
                let (m, _) = manifest::load_manifest(&client)
                    .await
                    .map_err(|e| format!("{e:#}"))?;
                *state.manifest.lock().unwrap() = Some(m.clone());
                m
            }
        }
    };
    let mut launcher_state = manifest::load_state();
    let prep = installer::prepare_game(
        &app,
        &client,
        &mf,
        hw.recommended_tier,
        &mut launcher_state,
        true,
    )
    .await
    .map_err(|e| format!("{e:#}"))?;
    Ok(prep.warnings)
}

#[tauri::command]
async fn reset_default_configs(state: State<'_, AppState>) -> Result<usize, String> {
    if state.game_running.load(Ordering::SeqCst) {
        return Err("遊戲正在執行中，請先關閉遊戲再套用預設設定。".to_string());
    }
    let client = installer::make_http_client().map_err(|e| format!("{e:#}"))?;
    let mf = {
        let cached = state.manifest.lock().unwrap().clone();
        match cached {
            Some(m) => m,
            None => {
                let (m, _) = manifest::load_manifest(&client)
                    .await
                    .map_err(|e| format!("{e:#}"))?;
                *state.manifest.lock().unwrap() = Some(m.clone());
                m
            }
        }
    };
    let mut launcher_state = manifest::load_state();
    installer::apply_default_configs(&mf, &mut launcher_state, true)
        .map(|s| s.total())
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn open_data_folder(kind: String) -> Result<(), String> {
    let target = match kind.as_str() {
        "mods" => manifest::instance_dir().join("mods"),
        "logs" => manifest::instance_dir().join("logs"),
        "root" => manifest::data_dir(),
        _ => manifest::instance_dir(),
    };
    std::fs::create_dir_all(&target).map_err(|e| format!("{e:#}"))?;
    let status = if cfg!(target_os = "windows") {
        Command::new("explorer").arg(&target).spawn()
    } else if cfg!(target_os = "macos") {
        Command::new("open").arg(&target).spawn()
    } else {
        Command::new("xdg-open").arg(&target).spawn()
    };
    status.map(|_| ()).map_err(|e| format!("無法開啟資料夾：{e:#}"))
}

#[tauri::command]
fn open_external_url(app: AppHandle, url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("僅支援開啟 http/https 網址".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|e| format!("{e:#}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(AppState::default())
        .invoke_handler(tauri::generate_handler![
            get_hardware_profile,
            get_bootstrap_data,
            refresh_manifest,
            save_launcher_state,
            login_microsoft,
            cancel_login_microsoft,
            try_auto_login,
            logout_microsoft,
            launch_game,
            repair_instance,
            reset_default_configs,
            open_data_folder,
            open_external_url
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}