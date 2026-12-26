# Wynn Client

專為 **Wynncraft** 打造的獨立桌面啟動器（Minecraft **1.21.11**／Fabric **0.20.1**），採用 **Tauri v2 + Rust + Vanilla JS** 建置，開箱即用並內建繁體中文介面與模組管理。

- **GitHub 原始碼倉庫**：https://github.com/Lin8x2/wynn-client
- **下載頁面（GitHub Pages）**：https://Lin8x2.github.io/wynn-client/
- **最新版安裝檔（GitHub Releases）**：https://github.com/Lin8x2/wynn-client/releases/latest

> **聲明**：本專案為非官方社群專案，與 **Wynncraft**、**Mojang Studios** 或 **Microsoft** 無任何關聯、從屬或官方背書。使用本啟動器需擁有正版 Minecraft: Java Edition 帳號。

---

## 功能亮點

- **免手動安裝 Java**
  啟動器會自動將獨立的 **Java 21** 下載並管理於 `%APPDATA%\WynnClientLauncher\runtime\java-21\`（依序嘗試 Adoptium JRE → Adoptium JDK → Azul Zulu JRE），不依賴、也不會更動玩家的系統 Java。
- **智慧硬體分級推薦**
  啟動時自動偵測 CPU 核心數、系統記憶體與顯卡 VRAM，推薦適合的遊玩分級與記憶體配置：
  - **Lite（省電核心）**：適合筆電、內顯或較小記憶體環境。
  - **Standard（標準順暢）**：平衡畫質與幀數的預設推薦。
  - **Ultra（完整光影）**：具備獨立顯卡與充足記憶體時的完整體驗。
- **模組 `.jar.disabled` 停用不刪除**
  關閉選用模組或命中衝突排除規則時，啟動器只會將檔案更名為 `.jar.disabled`；日後重新啟用且雜湊值相符時會直接改回 `.jar`，不必重複下載。介面採用 Prism 風格 7 大摺疊分類表格，滑鼠移過或點選即可在右側檢視繁體中文簡介。
- **預設繁體中文與安全按鍵設定**
  首次啟動自動合併安全預設（`lang: zh_tw`、Wynncraft 伺服器 `play.wynncraft.com`、常用按鍵與模組設定），**不會覆蓋玩家既有的自訂設定**；若需要還原預設，也可在設定頁先備份 `.bak` 後重新套用。
- **獨立資料目錄與外觀自訂**
  所有遊戲實例、模組、快取與設定皆保存於 `%APPDATA%\WynnClientLauncher\`，更新啟動器本體不會清除資料與登入狀態；並提供 HMCL 風格外觀面板、內建背景輪播與設定 JSON 匯入／匯出。
- **安全的 Microsoft 正版登入**
  採用本機 Loopback OAuth2 PKCE 流程，Refresh Token 直接存放於 Windows 認證管理員（Keyring），不經過任何第三方帳號伺服器。

---

## 下載與安裝

1. 前往 [GitHub Releases](https://github.com/Lin8x2/wynn-client/releases/latest) 下載最新的 Windows 安裝檔（`.exe` 或 `.msi`）。
2. 執行安裝檔並開啟 **Wynn Client**。
3. 點擊「Microsoft 登入」，於系統預設瀏覽器完成正版帳號授權。
4. 確認硬體推薦分級與想啟用的選用模組，按下啟動即可自動下載 Java 21、Fabric 與模組並連線至 Wynncraft。

---

## Windows SmartScreen 提醒

由於本專案為免費開源軟體，發布的 Windows 安裝檔尚未購買商業程式碼簽章（Code Signing Certificate），首次執行時 Windows SmartScreen 可能會顯示「**Windows 已保護您的電腦**」警示。

請點選警示視窗中的：
1. **其他資訊**（More info）
2. **仍要執行**（Run anyway）

本專案原始碼完全公開，你也可以檢視本倉庫程式碼並依照下方指令自行建置。

---

## 本機開發與打包

### 環境需求

- Node.js LTS（含 npm）
- Rust（含 Windows MSVC 工具鏈與 Tauri v2 建置需求）
- Python 3.11+（僅維護預設設定與模組清單時使用）

### 常用指令

```powershell
# 安裝前端依賴
npm install

# 啟動本機開發模式
npm run tauri dev

# 打包正式安裝檔（輸出於 src-tauri/target/release/bundle/）
npm run tauri build
```

### 維護預設設定與模組清單

```powershell
# 匯出安全預設設定至 defaults/
python tools/export_defaults.py

# 重新產生模組清單 tools/manifest.draft.json
python tools/build_manifest.py
```

更新清單後，請將 `tools/manifest.draft.json` 複製到 `docs/manifest.json` 並推送至 GitHub Pages。

> **提醒**：`tools/` 目錄不會被打包進最終的 `.exe`；玩家端完全不需要 CurseForge API Key。正式版啟動器會從 `src-tauri/src/manifest.rs` 中的 `REMOTE_MANIFEST_URL` 讀取託管於 GitHub Pages 的遠端 `manifest.json`。

---

## 免責聲明

本專案為非官方社群專案，與 **Wynncraft**、**Mojang Studios**、**Microsoft** 及各第三方模組作者無關。所有模組與 Minecraft 遊戲資源皆直接來自其官方或公開發布來源（如 Modrinth、CurseForge、GitHub Releases、Mojang 官方伺服器），相關著作權與商標歸原權利人所有。

## 授權條款

本專案原始碼採用 [MIT License](./LICENSE) 授權。

> 本倉庫的 MIT 授權僅適用於啟動器原始碼，不包含 GitHub Releases 附加的閉源 `wynn-esc` JAR 檔。
