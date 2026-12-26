# Wynn Client (`wynn-client-launcher`) 開發規範

## 專案架構
- 技術棧：Tauri v2 + Vanilla JS（`src/`，無建置框架）+ Rust（`src-tauri/`）+ Python 清單工具（`tools/build_manifest.py`）。
- 執行期資料固定於 `%APPDATA%\WynnClientLauncher\`，遊戲與登入狀態不得隨更新啟動器而清除。
- `tools/` 不會打包進 `.exe`；正式版改由 `src-tauri/src/manifest.rs` 的 `REMOTE_MANIFEST_URL` 讀取遠端 `manifest.json`。

## 絕對禁止
- 絕不可加入、推薦或打包 `ResourcePackCached`（`rpc`），它會導致 Wynntils 啟動崩潰。
- 絕不可讀取、印出、硬編碼或提交 `tools/.cf_api_key` 或任何金鑰。
- 玩家端不得依賴 CurseForge API Key。
- 不要為了套用小修改而整檔覆蓋 `src/main.js`，務必保留 `BUILTIN_BG_SLIDES`（`bg-01.webp` ~ `bg-05.webp`）、HMCL 外觀面板與 JSON 匯入匯出。

## 核心行為規範
- **獨立內建 Java**：`src-tauri/src/installer.rs` 的 `ensure_managed_java` 必須使用 `%APPDATA%\WynnClientLauncher\runtime\java-{major}\`，不借用玩家系統 Java；依序嘗試 Adoptium JRE → Adoptium JDK → Azul Zulu JRE。
- **停用不刪除**：關閉選用模組或命中排除規則時，將 `.jar` 改名為 `.jar.disabled`；重開且雜湊相符時直接改回 `.jar` 免重抓。
- **模組分類規則**：
  - 必裝遠端模組（`REQUIRED_GITHUB_MODS`）：鎖定 `WynnVoiceChat`（`DevScyu/WynnVoiceChat`）。
  - 核心必裝（`CORE_PREFIXES`）：含 `zoomify`、`wynndialogueskip` 等核心模組；`wynnmounts` 已改為選用模組。
  - 非核心選用模組：`wynnvp`、`classkeybindprofiles`、`wynnaspects`、`wynnbuild`、`wynnhandscale`、`wynnmod`、`wynnventory`、`wynnmounts`（切勿重新加入 `CORE_PREFIXES`）。
  - 7 大摺疊分類：`核心必裝`（預設收合）、`Wynncraft 擴充`、`視角與動作`、`畫面與氛圍`、`音效與語音`、`實用工具`、`光影與遠景`。
- **模組列表 UI**：Prism 風格 5 欄緊湊表格（`啟用`｜`圖示`｜`名稱`｜`版本`｜`託管平台`），採 7 組摺疊式分類群組；必裝模組排在上方並鎖定方形勾選框；滑鼠移過列時在右側顯示繁體中文簡介，點選列可鎖定右側簡介、再次點選取消鎖定。
- **預設按鍵與設定**：`tools/export_defaults.py` 由 Prism 實例唯讀匯出安全預設至 `defaults/`（`options.default.txt` 與白名單 `config/`），由 `tools/build_manifest.py` 內嵌為 `manifest.default_configs`；啟動器首次或新增鍵時自動合併（不覆蓋玩家既有自訂），並可於設定頁手動備份 `.bak` 後重套。
- **中文化**：新增或調整中文簡介優先寫入 `tools/zh_overrides.json`，維持 `tools/missing_zh.json` 為 `[]`。

## 驗證指令
- 修改 Python 後：`python -m py_compile tools/export_defaults.py tools/build_manifest.py`
- 匯出預設設定：`python tools/export_defaults.py`
- 更新清單：`python tools/build_manifest.py`
- 修改 Rust 後：`cargo check --manifest-path src-tauri/Cargo.toml`
- 實際執行測試：`npm run tauri dev`