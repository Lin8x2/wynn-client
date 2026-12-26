<p align="center">
  <img src="docs/assets/logo-rounded.png" alt="Wynn client Logo" width="112" />
</p>

# Wynn client

專為 **Wynncraft** 打造的開箱即用 Windows 桌面啟動器（支援 Minecraft **1.21.11**／Fabric），採用 **Tauri v2 + Rust + Vanilla JS** 建置，提供清爽的繁體中文介面與自動化環境配置。

- **下載頁面（GitHub Pages）**：https://Lin8x2.github.io/wynn-client/
- **最新版安裝檔（GitHub Releases）**：https://github.com/Lin8x2/wynn-client/releases/latest
- **GitHub 原始碼倉庫**：https://github.com/Lin8x2/wynn-client

> **聲明**：本專案為非官方社群工具，與 **Wynncraft** 及 **Mojang／Microsoft** 無關。使用本啟動器需擁有正版 Minecraft: Java Edition 帳號。

---

## 核心特色

- **免手動安裝 Java**
  首次啟動自動下載並配置所需執行環境，開裝即玩，不干擾系統既有環境。
- **硬體智慧偵測**
  依 CPU、記憶體與顯示卡自動推薦順暢設定與記憶體上限，亦可隨時手動微調。
- **開箱即用繁中與按鍵**
  內建預設繁體中文介面、常用按鍵與 Wynncraft 相關設定，不覆蓋既有自訂項目。
- **一鍵登入直連伺服器**
  整合 Microsoft 帳號登入與自動進服，並支援自動接受伺服器材質包。
- **模組自由開關與中文簡介**
  核心必裝自動維護，選用功能與光影可依喜好一鍵切換，並提供完整繁中說明。
- **可自訂外觀與背景**
  內建高畫質風景輪播，也支援自訂主題色、透明度與上傳個人背景圖。

---

## 下載與安裝

1. 前往 [Wynn client 下載頁面](https://Lin8x2.github.io/wynn-client/) 或 [GitHub Releases](https://github.com/Lin8x2/wynn-client/releases/latest) 取得最新的 Windows 10/11 (64-bit) 安裝檔。
2. 執行安裝檔。若出現 Windows Defender SmartScreen 藍色警示視窗，請點選「**其他資訊**」→「**仍要執行**」（詳細圖解請見[下載頁面的安裝教學](https://Lin8x2.github.io/wynn-client/#install)）。
3. 開啟 **Wynn client**，透過 Microsoft 帳號完成官方 OAuth 登入（憑證僅存於本機 Windows 認證管理員）。
4. 確認推薦設定並按下啟動，即可自動準備完成並進入 Wynncraft。

---

## 安全性與驗證

- **為什麼會出現 Windows SmartScreen 提醒？**
  本專案為免費個人開源啟動器，未購買商業數位程式碼簽章，Windows 因此會標示為「未知的發行者」；新發布且下載量仍在累積的程式也會被 SmartScreen 預設攔截提醒，並非偵測到病毒。
- **如何自行驗證檔案？**
  下載後可在 PowerShell 執行以下命令取得檔案雜湊，並與 [Wynn client 安全驗證頁面](https://Lin8x2.github.io/wynn-client/#security) 所列的 SHA-256 與 VirusTotal 報告進行比對（尚未發布的掃描數據會清楚標示為待更新，以網頁最新公布內容為準）：
  ```powershell
  Get-FileHash "$env:USERPROFILE\Downloads\Wynn client_0.1.0_x64-setup.exe" -Algorithm SHA256
  ```
- **帳號與模組說明**：啟動器採用 Microsoft 官方 OAuth 登入流程，不存取玩家密碼；`wynn-esc` 為閉源模組，暫放於 GitHub Releases，之後將於 Modrinth 上架。完整公開原始碼與建置紀錄請見本倉庫與 [GitHub Actions](https://github.com/Lin8x2/wynn-client/actions)。

---

## 問題回報

`wynn-esc` 模組原始碼維持私有，所有問題回報與功能建議皆統一收進公開的 `wynn-client` 倉庫追蹤：

- [回報啟動器問題（Wynn client）](https://github.com/Lin8x2/wynn-client/issues/new?template=launcher-bug.yml)
- [回報模組問題（wynn-esc）](https://github.com/Lin8x2/wynn-client/issues/new?template=wynn-esc-bug.yml)
- [提出功能建議（啟動器 / wynn-esc）](https://github.com/Lin8x2/wynn-client/issues/new?template=feature-request.yml)

---

## 本機開發與打包

### 環境需求

- Node.js LTS（含 npm）
- Rust（含 Windows MSVC 工具鏈與 Tauri v2 建置需求）

### 常用指令

Microsoft 登入所需的 `AZURE_CLIENT_ID` 改由編譯期環境變數注入；執行開發模式或打包前請自行設定（未設定時仍可建置，但在登入時會提示設定 `AZURE_CLIENT_ID`）：

```powershell
# 設定 Microsoft OAuth Client ID（請換成你自己的值）
$env:AZURE_CLIENT_ID = "<你的 Azure Client ID>"

# 安裝依賴
npm install

# 啟動本機開發模式
npm run tauri dev

# 打包正式安裝檔
npm run tauri build
```

---

## 免責聲明

本專案為非官方社群工具，與 **Wynncraft**、**Mojang Studios** 及 **Microsoft** 無關。所有遊戲資源與第三方模組皆自官方或公開來源取得，相關權利歸原創作者所有。

## 授權條款

本專案原始碼採用 [MIT License](./LICENSE) 授權。

> 本倉庫的 MIT 授權僅適用於啟動器原始碼，不包含暫放於 GitHub Releases 的閉源 wynn-esc JAR 檔。
