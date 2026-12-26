use anyhow::{anyhow, bail, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use keyring::Entry;
use rand::Rng;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

/// 於編譯期透過環境變數 AZURE_CLIENT_ID 注入已通過 Mojang 審核的 Azure 應用程式 Client ID
const AZURE_CLIENT_ID: Option<&str> = option_env!("AZURE_CLIENT_ID");

fn azure_client_id() -> Result<&'static str> {
    match AZURE_CLIENT_ID.map(str::trim) {
        Some(id) if !id.is_empty() && id != "PASTE_YOUR_AZURE_CLIENT_ID_HERE" => Ok(id),
        _ => bail!("尚未設定 Azure Client ID，請自行設定 AZURE_CLIENT_ID 環境變數後重新建置"),
    }
}

const MS_AUTH_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const MS_TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";
const XBL_AUTH_URL: &str = "https://user.auth.xboxlive.com/user/authenticate";
const XSTS_AUTH_URL: &str = "https://xsts.auth.xboxlive.com/xsts/authorize";
const MC_LOGIN_URL: &str = "https://api.minecraftservices.com/authentication/login_with_xbox";
const MC_ENTITLEMENTS_URL: &str = "https://api.minecraftservices.com/entitlements/mcstore";
const MC_PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

const KEYRING_SERVICE: &str = "WynnClientLauncher";
const KEYRING_USER: &str = "ms_refresh_token";
const OAUTH_SCOPE: &str = "XboxLive.signin offline_access";

/// 啟動遊戲時要帶給 JVM / Minecraft 的完整驗證資料
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MinecraftSession {
    pub username: String,
    pub uuid: String,
    pub access_token: String,
}

/// 回傳給前端顯示用的精簡帳號資訊（不含敏感 access_token）
#[derive(Debug, Clone, Serialize)]
pub struct PublicAccount {
    pub username: String,
    pub uuid: String,
}

#[derive(Deserialize)]
struct MsTokenResponse {
    access_token: String,
    refresh_token: Option<String>,
}

#[derive(Deserialize)]
struct XboxResponse {
    #[serde(rename = "Token")]
    token: String,
    #[serde(rename = "DisplayClaims")]
    display_claims: XboxDisplayClaims,
}

#[derive(Deserialize)]
struct XboxDisplayClaims {
    xui: Vec<XboxXui>,
}

#[derive(Deserialize)]
struct XboxXui {
    uhs: String,
}

#[derive(Deserialize)]
struct XstsError {
    #[serde(rename = "XErr")]
    x_err: Option<u64>,
}

#[derive(Deserialize)]
struct McLoginResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct EntitlementsResponse {
    items: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct McProfileResponse {
    id: String,
    name: String,
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent("WynnClientLauncher/0.1.0")
        .timeout(Duration::from_secs(20))
        .build()
        .context("無法建立 HTTP 用戶端")
}

fn random_url_safe(byte_len: usize) -> String {
    let mut bytes = vec![0u8; byte_len];
    rand::rng().fill_bytes(&mut bytes);
    URL_SAFE_NO_PAD.encode(&bytes)
}

fn pkce_challenge(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    URL_SAFE_NO_PAD.encode(digest)
}

fn save_refresh_token(token: &str) -> Result<()> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USER)?;
    entry.set_password(token)?;
    Ok(())
}

fn load_refresh_token() -> Option<String> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?;
    entry.get_password().ok()
}

pub fn logout() -> Result<()> {
    let entry = Entry::new(KEYRING_SERVICE, KEYRING_USER)?;
    match entry.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// 互動式登入：開啟預設瀏覽器 → 本機 Loopback 接回 auth code → 完成整條驗證鏈
pub async fn login_interactive(
    app: &AppHandle,
    cancel_rx: oneshot::Receiver<()>,
) -> Result<MinecraftSession>{
    let client_id = azure_client_id()?;

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("無法開啟本機登入回呼連接埠")?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}");

    let verifier = random_url_safe(32);
    let challenge = pkce_challenge(&verifier);
    let expected_state = random_url_safe(16);

    let mut auth_url = Url::parse(MS_AUTH_URL)?;
    auth_url
        .query_pairs_mut()
        .append_pair("client_id", client_id)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", &redirect_uri)
        .append_pair("response_mode", "query")
        .append_pair("scope", OAUTH_SCOPE)
        .append_pair("code_challenge", &challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("state", &expected_state)
        .append_pair("prompt", "select_account");

    app.opener()
        .open_url(auth_url.as_str(), None::<&str>)
        .context("無法開啟瀏覽器進行 Microsoft 登入")?;

let code = tokio::select! {
    _ = cancel_rx => bail!("已取消 Microsoft 登入"),
    res = tokio::time::timeout(
        Duration::from_secs(180),
        wait_for_oauth_code(&listener, port, &expected_state),
    ) => res.context("登入逾時，請重新點擊登入")??,
};

    let client = http_client()?;
    let ms_token: MsTokenResponse = client
        .post(MS_TOKEN_URL)
        .form(&[
            ("client_id", client_id),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect_uri.as_str()),
            ("code_verifier", verifier.as_str()),
            ("scope", OAUTH_SCOPE),
        ])
        .send()
        .await?
        .error_for_status()
        .context("交換 Microsoft Token 失敗")?
        .json()
        .await?;

    if let Some(ref rt) = ms_token.refresh_token {
        let _ = save_refresh_token(rt);
    }

    complete_minecraft_chain(&client, &ms_token.access_token).await
}

/// 啟動時靜默續期：讀取 Windows 認證管理員內的 refresh_token
pub async fn try_silent_login() -> Result<Option<MinecraftSession>> {
    let Ok(client_id) = azure_client_id() else {
        return Ok(None);
    };
    let Some(refresh_token) = load_refresh_token() else {
        return Ok(None);
    };

    let client = http_client()?;
    let resp = client
        .post(MS_TOKEN_URL)
        .form(&[
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_token.as_str()),
            ("scope", OAUTH_SCOPE),
        ])
        .send()
        .await?;

    if !resp.status().is_success() {
        let _ = logout();
        return Ok(None);
    }

    let ms_token: MsTokenResponse = resp.json().await?;
    if let Some(ref rt) = ms_token.refresh_token {
        let _ = save_refresh_token(rt);
    }

    let session = complete_minecraft_chain(&client, &ms_token.access_token).await?;
    Ok(Some(session))
}

async fn wait_for_oauth_code(
    listener: &TcpListener,
    port: u16,
    expected_state: &str,
) -> Result<String> {
    loop {
        let (mut socket, _) = listener.accept().await?;
        let mut buf = [0u8; 4096];
        let n = socket.read(&mut buf).await?;
        if n == 0 {
            continue;
        }
        let req = String::from_utf8_lossy(&buf[..n]);
        let Some(first_line) = req.lines().next() else {
            continue;
        };
        let target = first_line.split_whitespace().nth(1).unwrap_or("/");

        // 略過瀏覽器自動請求的 favicon.ico
        if target.starts_with("/favicon") {
            let _ = write_html(&mut socket, "404 Not Found", "Not found").await;
            continue;
        }

        let parsed = Url::parse(&format!("http://127.0.0.1:{port}{target}"))?;
        let mut code = None;
        let mut state = None;
        let mut err = None;
        for (k, v) in parsed.query_pairs() {
            match k.as_ref() {
                "code" => code = Some(v.into_owned()),
                "state" => state = Some(v.into_owned()),
                "error_description" | "error" => err = Some(v.into_owned()),
                _ => {}
            }
        }

        if let Some(e) = err {
            let _ = write_html(&mut socket, "400 Bad Request", "登入已取消或失敗，請返回啟動器重試。").await;
            bail!("Microsoft 登入失敗：{e}");
        }

        if let Some(c) = code {
            if state.as_deref() != Some(expected_state) {
                let _ = write_html(&mut socket, "400 Bad Request", "安全性驗證失敗（state 不符）。").await;
                bail!("OAuth state 不符");
            }
            let _ = write_html(
                &mut socket,
                "200 OK",
                "登入成功！可以關閉此分頁並回到 Wynn Client 啟動器。",
            )
            .await;
            return Ok(c);
        }

        let _ = write_html(&mut socket, "200 OK", "正在等待登入回應...").await;
    }
}

async fn write_html(socket: &mut tokio::net::TcpStream, status: &str, msg: &str) -> Result<()> {
    let body = format!(
        "<!doctype html><html lang='zh-Hant'><meta charset='utf-8'>\
         <body style='background:#0f172a;color:#e2e8f0;font-family:sans-serif;\
         display:flex;align-items:center;justify-content:center;height:100vh;margin:0'>\
         <h2>{msg}</h2></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    socket.write_all(resp.as_bytes()).await?;
    Ok(())
}

async fn complete_minecraft_chain(
    client: &reqwest::Client,
    ms_access_token: &str,
) -> Result<MinecraftSession> {
    // 1. Xbox Live（Azure v2.0 令牌必須加前綴 "d="）
    let xbl: XboxResponse = client
        .post(XBL_AUTH_URL)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "Properties": {
                "AuthMethod": "RPS",
                "SiteName": "user.auth.xboxlive.com",
                "RpsTicket": format!("d={ms_access_token}")
            },
            "RelyingParty": "http://auth.xboxlive.com",
            "TokenType": "JWT"
        }))
        .send()
        .await?
        .error_for_status()
        .context("Xbox Live 驗證失敗")?
        .json()
        .await?;

    let uhs = xbl
        .display_claims
        .xui
        .first()
        .map(|x| x.uhs.as_str())
        .ok_or_else(|| anyhow!("Xbox Live 未回傳 user hash"))?;

    // 2. XSTS
    let xsts_resp = client
        .post(XSTS_AUTH_URL)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "Properties": {
                "SandboxId": "RETAIL",
                "UserTokens": [xbl.token]
            },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?;

    if !xsts_resp.status().is_success() {
        let err: XstsError = xsts_resp.json().await.unwrap_or(XstsError { x_err: None });
        let msg = match err.x_err {
            Some(2148916233) => "此 Microsoft 帳號尚未建立 Xbox 個人檔案，請先登入 xbox.com 建立",
            Some(2148916235) => "此帳號所在地區不支援 Xbox Live 服務",
            Some(2148916238) => "此帳號為未成年帳號，需先加入 Microsoft 家庭群組",
            _ => "XSTS 授權失敗",
        };
        bail!("{msg} ({:?})", err.x_err);
    }
    let xsts: XboxResponse = xsts_resp.json().await?;

    // 3. Minecraft Services Access Token
    let mc_resp = client
        .post(MC_LOGIN_URL)
        .header("Accept", "application/json")
        .json(&serde_json::json!({
            "identityToken": format!("XBL3.0 x={uhs};{}", xsts.token)
        }))
        .send()
        .await?;
    if !mc_resp.status().is_success() {
        let status = mc_resp.status();
        let text = mc_resp.text().await.unwrap_or_default();
        bail!("Minecraft Services 驗證失敗 ({status})：{text}");
    }
    let mc_login: McLoginResponse = mc_resp.json().await?;

    // 4. 確認正版擁有權
    let ent: EntitlementsResponse = client
        .get(MC_ENTITLEMENTS_URL)
        .bearer_auth(&mc_login.access_token)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if ent.items.is_empty() {
        // 註：透過 Xbox Game Pass 遊玩的帳號在 entitlements 可能回傳空陣列，
        // 仍可嘗試讀取 profile，由 profile API 最後把關是否真的可建立/取得角色。
        let check_profile = client
            .get(MC_PROFILE_URL)
            .bearer_auth(&mc_login.access_token)
            .send()
            .await?;
        if !check_profile.status().is_success() {
            bail!("此帳號未持有 Minecraft: Java Edition");
        }
    }

    // 5. 取得玩家名稱與 UUID
    let profile_resp = client
        .get(MC_PROFILE_URL)
        .bearer_auth(&mc_login.access_token)
        .send()
        .await?;
    if profile_resp.status().as_u16() == 404 {
        bail!("帳號已持有遊戲，但尚未建立 Minecraft 角色名稱，請先至 minecraft.net 設定");
    }
    let profile: McProfileResponse = profile_resp.error_for_status()?.json().await?;

    Ok(MinecraftSession {
        username: profile.name,
        uuid: profile.id,
        access_token: mc_login.access_token,
    })
}