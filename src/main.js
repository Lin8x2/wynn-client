const TIER_META = {
  lite: { label: "省電模式", desc: "專注流暢度，只保留核心與最佳化模組", rank: 0 },
  standard: { label: "標準順暢", desc: "核心模組＋越肩視角、動作與環境音效", rank: 1 },
  ultra: { label: "高畫質光影", desc: "完整特效與 WynnIris 光影載入器", rank: 2 },
};

const IMPACT_META = {
  low: { label: "輕量", cls: "impact-low" },
  medium: { label: "中等", cls: "impact-medium" },
  high: { label: "吃效能", cls: "impact-high" },
};

const THEME_STORAGE_KEY = "wynn_launcher_theme_v1";
const DEFAULT_THEME = {
  navPos: "left",
  dockPos: "bottom-right",
  glassOpacity: 72,
  glassBlur: 16,
  bgDim: 34,
  accent: "#38bdf8",
  bgZoom: true,
  slideSec: 10,
};

const BUILTIN_BG_SLIDES = [
  { name: "bg-01", url: "./assets/backgrounds/bg-01.webp" },
  { name: "bg-02", url: "./assets/backgrounds/bg-02.webp" },
  { name: "bg-03", url: "./assets/backgrounds/bg-03.webp" },
  { name: "bg-04", url: "./assets/backgrounds/bg-04.webp" },
  { name: "bg-05", url: "./assets/backgrounds/bg-05.webp" },
];

const state = {
  hardware: null,
  manifest: null,
  manifestSource: "none",
  manifestError: null,
  loginError: null,
  launcherState: {
    selected_tier: null,
    custom_ram_mb: null,
    auto_join: true,
    user_enabled_ids: [],
    user_disabled_ids: [],
    managed_filenames: [],
  },
  account: null,
  modSortKey: "default",
  modSortDir: "asc",
  lockedModKey: null,
  hoverModKey: null,
  collapsedGroups: new Set(["核心必裝"]),
  busy: false,
  gameRunning: false,
  lastLogPath: "",
  theme: { ...DEFAULT_THEME },
};

const bgRuntime = {
  customSlides: [], // 玩家自行上傳（存於 IndexedDB，可刪除）
  slides: [],       // 目前實際輪播清單（優先 customSlides，否則 BUILTIN_BG_SLIDES）
  activeIdx: 0,
  layerToggle: false,
  timer: null,
  canvasStarted: false,
  loadSeq: 0,
};

const invoke = (...args) => {
  if (!window.__TAURI__?.core?.invoke) {
    throw new Error("找不到 window.__TAURI__.core.invoke，請確認 tauri.conf.json 已開啟 withGlobalTauri: true");
  }
  return window.__TAURI__.core.invoke(...args);
};

const listenEvent = (name, handler) => {
  if (window.__TAURI__?.event?.listen) {
    return window.__TAURI__.event.listen(name, handler);
  }
  return Promise.resolve(() => {});
};

const $ = (id) => document.getElementById(id);

const esc = (s) =>
  String(s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");

function clampNum(val, min, max, fallback) {
  const n = Number(val);
  if (!Number.isFinite(n)) return fallback;
  return Math.min(max, Math.max(min, n));
}

function hexToRgbTuple(hex) {
  const clean = String(hex || "").trim().replace("#", "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "56, 189, 248";
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  return `${r}, ${g}, ${b}`;
}

function pickPrimaryFg(hex) {
  const clean = String(hex || "").trim().replace("#", "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "#041320";
  const r = parseInt(clean.slice(0, 2), 16);
  const g = parseInt(clean.slice(2, 4), 16);
  const b = parseInt(clean.slice(4, 6), 16);
  const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255;
  return lum > 0.45 ? "#041320" : "#f8fafc";
}

function shiftHexLightness(hex, delta) {
  const clean = String(hex || "").trim().replace("#", "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return "#22d3ee";
  const clampByte = (v) => Math.max(0, Math.min(255, Math.round(v)));
  const r = clampByte(parseInt(clean.slice(0, 2), 16) + delta);
  const g = clampByte(parseInt(clean.slice(2, 4), 16) + delta);
  const b = clampByte(parseInt(clean.slice(4, 6), 16) + delta);
  return `#${[r, g, b].map((x) => x.toString(16).padStart(2, "0")).join("")}`;
}

/* ==================== 外觀主題與 JSON 互通 ==================== */

function loadTheme() {
  try {
    const raw = localStorage.getItem(THEME_STORAGE_KEY);
    if (!raw) return;
    applyThemeObject(JSON.parse(raw), false);
  } catch {
    state.theme = { ...DEFAULT_THEME };
  }
}

function saveTheme() {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, JSON.stringify(state.theme));
  } catch {
    /* ignore quota errors */
  }
}

function applyThemeObject(obj, shouldSave = true) {
  if (!obj || typeof obj !== "object") return;
  const prevSlideSec = state.theme.slideSec;
  const pick = (...keys) => {
    for (const k of keys) {
      if (obj[k] !== undefined && obj[k] !== null) return obj[k];
    }
    return undefined;
  };

  const navRaw = String(pick("navPos", "nav_pos", "navPosition", "nav") ?? state.theme.navPos);
  const dockRaw = String(pick("dockPos", "dock_pos", "dockPosition", "dock") ?? state.theme.dockPos);
  const opacityRaw = pick("glassOpacity", "glass_opacity", "opacity");
  const blurRaw = pick("glassBlur", "glass_blur", "blur");
  const dimRaw = pick("bgDim", "bg_dim", "dim", "scrim");
  const accentRaw = String(pick("accent", "accentColor", "accent_color") ?? state.theme.accent);
  const zoomRaw = pick("bgZoom", "bg_zoom", "kenBurns", "slideshowZoom");
  const slideRaw = pick("slideSec", "slide_sec", "slideInterval", "intervalSec");

  let normOpacity = opacityRaw !== undefined ? Number(opacityRaw) : state.theme.glassOpacity;
  if (Number.isFinite(normOpacity) && normOpacity > 0 && normOpacity <= 1) normOpacity *= 100;

  let normDim = dimRaw !== undefined ? Number(dimRaw) : state.theme.bgDim;
  if (Number.isFinite(normDim) && normDim >= 0 && normDim <= 1 && String(dimRaw).includes(".")) {
    normDim *= 100;
  }

  state.theme = {
    navPos: ["left", "top"].includes(navRaw) ? navRaw : state.theme.navPos,
    dockPos: ["bottom-left", "center", "bottom-right"].includes(dockRaw)
      ? dockRaw
      : state.theme.dockPos,
    glassOpacity: Math.round(clampNum(normOpacity, 35, 95, DEFAULT_THEME.glassOpacity)),
    glassBlur: Math.round(clampNum(blurRaw, 0, 28, DEFAULT_THEME.glassBlur)),
    bgDim: Math.round(clampNum(normDim, 0, 75, DEFAULT_THEME.bgDim)),
    accent: /^#[0-9a-fA-F]{6}$/.test(accentRaw) ? accentRaw : state.theme.accent,
    bgZoom: typeof zoomRaw === "boolean" ? zoomRaw : state.theme.bgZoom,
    slideSec: Math.round(clampNum(slideRaw, 5, 30, DEFAULT_THEME.slideSec)),
  };

  renderTheme();
  applyZoomToVisibleSlide();
  if (prevSlideSec !== state.theme.slideSec) {
    restartSlideshowTimer();
  }
  if (shouldSave) saveTheme();
}

function renderTheme() {
  const t = state.theme;
  const root = document.documentElement;
  const op = t.glassOpacity / 100;
  const opStrong = Math.min(0.94, op + 0.14);
  const opHover = Math.min(0.88, op + 0.08);

  root.style.setProperty("--accent", t.accent);
  root.style.setProperty("--accent-rgb", hexToRgbTuple(t.accent));
  root.style.setProperty("--accent-2", shiftHexLightness(t.accent, 22));
  root.style.setProperty("--btn-primary-fg", pickPrimaryFg(t.accent));
  root.style.setProperty("--glass-opacity", op.toFixed(2));
  root.style.setProperty("--panel-strong", `rgba(12, 21, 38, ${opStrong.toFixed(2)})`);
  root.style.setProperty("--panel-hover", `rgba(24, 40, 68, ${opHover.toFixed(2)})`);
  root.style.setProperty("--glass-blur", `${t.glassBlur}px`);
  root.style.setProperty("--bg-dim", (t.bgDim / 100).toFixed(2));

  const shell = $("appShell");
  if (shell) {
    shell.dataset.nav = t.navPos;
    shell.dataset.dock = t.dockPos;
  }

  const stage = $("bgStage");
  if (stage) {
    stage.classList.toggle("zoom-enabled", Boolean(t.bgZoom));
  }

  $("rngGlassOpacity").value = String(t.glassOpacity);
  $("valGlassOpacity").textContent = `${t.glassOpacity}%`;
  $("rngGlassBlur").value = String(t.glassBlur);
  $("valGlassBlur").textContent = `${t.glassBlur} px`;
  $("rngBgDim").value = String(t.bgDim);
  $("valBgDim").textContent = `${t.bgDim}%`;
  $("chkBgZoom").checked = Boolean(t.bgZoom);
  $("rngSlideSec").value = String(t.slideSec);
  $("valSlideSec").textContent = `${t.slideSec} 秒`;
  $("accentPicker").value = t.accent;

  document.querySelectorAll("#segNavPos .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.nav === t.navPos);
  });
  document.querySelectorAll("#segDockPos .seg-btn").forEach((b) => {
    b.classList.toggle("active", b.dataset.dock === t.dockPos);
  });
  document.querySelectorAll(".swatch").forEach((s) => {
    s.classList.toggle("active", s.dataset.color.toLowerCase() === t.accent.toLowerCase());
  });
}

function applyZoomToVisibleSlide() {
  [$("bgSlideA"), $("bgSlideB")].forEach((el) => {
    if (!el) return;
    if (el.classList.contains("visible") && state.theme.bgZoom) {
      el.classList.add("zooming");
    } else {
      el.classList.remove("zooming");
    }
  });
}

/* ==================== 背景截圖（IndexedDB 持久化 + 幻燈片） ==================== */

function openBgDb() {
  return new Promise((resolve, reject) => {
    if (!window.indexedDB) {
      reject(new Error("IndexedDB 不可用"));
      return;
    }
    const req = indexedDB.open("wynn_launcher_bg", 1);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains("slides")) {
        db.createObjectStore("slides", { keyPath: "id", autoIncrement: true });
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function dbGetAllSlides() {
  const db = await openBgDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("slides", "readonly");
    const req = tx.objectStore("slides").getAll();
    req.onsuccess = () => resolve(req.result || []);
    req.onerror = () => reject(req.error);
  });
}

async function dbAddSlide(name, blob) {
  const db = await openBgDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("slides", "readwrite");
    const req = tx.objectStore("slides").add({ name, blob, createdAt: Date.now() });
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}

async function dbDeleteSlide(id) {
  const db = await openBgDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("slides", "readwrite");
    const req = tx.objectStore("slides").delete(id);
    req.onsuccess = () => resolve();
    req.onerror = () => reject(req.error);
  });
}

async function dbClearSlides() {
  const db = await openBgDb();
  return new Promise((resolve, reject) => {
    const tx = db.transaction("slides", "readwrite");
    const req = tx.objectStore("slides").clear();
    req.onsuccess = () => resolve();
    req.onerror = () => reject(req.error);
  });
}

async function loadSavedBackgrounds() {
  try {
    const records = await dbGetAllSlides();
    bgRuntime.customSlides.forEach((s) => URL.revokeObjectURL(s.url));
    bgRuntime.customSlides = records.map((r) => ({
      id: r.id,
      name: r.name || "screenshot",
      url: URL.createObjectURL(r.blob),
      builtin: false,
    }));
  } catch {
    bgRuntime.customSlides = [];
  }

  if (bgRuntime.customSlides.length > 0) {
    bgRuntime.slides = bgRuntime.customSlides;
  } else {
    bgRuntime.slides = BUILTIN_BG_SLIDES.map((item, idx) => ({
      id: `builtin-${idx}`,
      name: item.name || item.url.split("/").pop() || `bg-${idx + 1}`,
      url: item.url,
      builtin: true,
    }));
  }

  bgRuntime.activeIdx = 0;
  renderBgThumbs();
  showCurrentSlide(true);
  restartSlideshowTimer();
}

async function handleImageFiles(fileList) {
  const files = [...(fileList || [])].filter(
    (f) => f.type.startsWith("image/") || /\.(png|jpe?g|webp)$/i.test(f.name || "")
  );
  if (!files.length) {
    $("themeStatus").textContent = "請選擇 PNG、JPG 或 WebP 圖片檔。";
    return;
  }
  const remain = Math.max(0, 20 - bgRuntime.customSlides.length);
  const batch = files.slice(0, remain);
  if (!batch.length) {
    $("themeStatus").textContent = "最多可儲存 20 張自訂背景截圖，請先刪除部分圖片。";
    return;
  }
  try {
    for (const f of batch) {
      await dbAddSlide(f.name, f);
    }
    await loadSavedBackgrounds();
    $("themeStatus").textContent = `已加入 ${batch.length} 張截圖，目前共 ${bgRuntime.customSlides.length} 張自訂圖片。`;
  } catch (err) {
    $("themeStatus").textContent = `儲存圖片失敗：${err}`;
  }
}

function renderBgThumbs() {
  const el = $("bgThumbs");
  if (!bgRuntime.slides.length) {
    el.innerHTML = "";
    return;
  }
  el.innerHTML = bgRuntime.slides
    .map((s) =>
      s.builtin
        ? `<div class="bg-thumb" title="${esc(s.name)}（內建預設）"><img src="${s.url}" alt="${esc(s.name)}" /></div>`
        : `
      <div class="bg-thumb" title="${esc(s.name)}">
        <img src="${s.url}" alt="${esc(s.name)}" />
        <button class="bg-thumb-del" data-id="${s.id}" aria-label="移除">×</button>
      </div>`
    )
    .join("");
  el.querySelectorAll(".bg-thumb-del").forEach((btn) => {
    btn.onclick = async () => {
      await dbDeleteSlide(Number(btn.dataset.id));
      await loadSavedBackgrounds();
      $("themeStatus").textContent = "已移除背景圖片。";
    };
  });
}

function showCurrentSlide(immediate = false) {
  const a = $("bgSlideA");
  const b = $("bgSlideB");
  const canvas = $("bgCanvas");
  if (!bgRuntime.slides.length) {
    a.classList.remove("visible", "zooming");
    b.classList.remove("visible", "zooming");
    canvas.style.opacity = "1";
    return;
  }

  const slide = bgRuntime.slides[bgRuntime.activeIdx % bgRuntime.slides.length];
  const seq = ++bgRuntime.loadSeq;
  const probe = new Image();
  probe.onload = () => {
    if (seq !== bgRuntime.loadSeq) return;
    canvas.style.opacity = "0";
    const incoming = bgRuntime.layerToggle ? b : a;
    const outgoing = bgRuntime.layerToggle ? a : b;
    bgRuntime.layerToggle = !bgRuntime.layerToggle;

    incoming.style.backgroundImage = `url("${slide.url}")`;
    incoming.classList.remove("zooming");
    void incoming.offsetWidth;
    if (immediate) {
      incoming.style.transition = "none";
      incoming.classList.add("visible");
      void incoming.offsetWidth;
      incoming.style.transition = "";
    } else {
      incoming.classList.add("visible");
    }
    if (state.theme.bgZoom) {
      incoming.classList.add("zooming");
    }
    outgoing.classList.remove("visible", "zooming");
  };
  probe.onerror = () => {
    if (seq !== bgRuntime.loadSeq) return;
    console.warn("背景圖片載入失敗：", slide.url);
    a.classList.remove("visible", "zooming");
    b.classList.remove("visible", "zooming");
    canvas.style.opacity = "1";
  };
  probe.src = slide.url;
}

function restartSlideshowTimer() {
  if (bgRuntime.timer) {
    clearInterval(bgRuntime.timer);
    bgRuntime.timer = null;
  }
  if (bgRuntime.slides.length > 1) {
    bgRuntime.timer = setInterval(() => {
      bgRuntime.activeIdx = (bgRuntime.activeIdx + 1) % bgRuntime.slides.length;
      showCurrentSlide(false);
    }, state.theme.slideSec * 1000);
  }
}

/* 預設程序化奇幻暮光風景（未上傳截圖時的質感背景） */
function startDefaultBackdrop() {
  if (bgRuntime.canvasStarted) return;
  bgRuntime.canvasStarted = true;
  const canvas = $("bgCanvas");
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  const draw = () => {
    const w = (canvas.width = window.innerWidth);
    const h = (canvas.height = window.innerHeight);

    const sky = ctx.createLinearGradient(0, 0, 0, h);
    sky.addColorStop(0, "#050b16");
    sky.addColorStop(0.45, "#0d223d");
    sky.addColorStop(0.75, "#153a5a");
    sky.addColorStop(1, "#091828");
    ctx.fillStyle = sky;
    ctx.fillRect(0, 0, w, h);

    const glow = ctx.createRadialGradient(w * 0.72, h * 0.24, 10, w * 0.72, h * 0.24, w * 0.42);
    glow.addColorStop(0, "rgba(125, 211, 252, 0.34)");
    glow.addColorStop(0.45, "rgba(56, 189, 248, 0.12)");
    glow.addColorStop(1, "rgba(56, 189, 248, 0)");
    ctx.fillStyle = glow;
    ctx.fillRect(0, 0, w, h);

    for (let i = 0; i < 90; i++) {
      const x = ((i * 197.3) % 1) * w;
      const y = ((i * 89.7) % 1) * h * 0.56;
      const r = i % 3 === 0 ? 1.5 : 0.9;
      ctx.fillStyle = `rgba(224, 242, 254, ${0.18 + (i % 5) * 0.12})`;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fill();
    }

    const drawRidge = (baseY, amp, freq, phase, color) => {
      ctx.beginPath();
      ctx.moveTo(0, h);
      for (let x = 0; x <= w; x += 24) {
        const y =
          baseY -
          Math.abs(Math.sin(x * freq + phase)) * amp -
          Math.sin(x * freq * 2.3 + phase * 1.4) * (amp * 0.32);
        ctx.lineTo(x, y);
      }
      ctx.lineTo(w, h);
      ctx.closePath();
      ctx.fillStyle = color;
      ctx.fill();
    };

    drawRidge(h * 0.74, h * 0.16, 0.0028, 0.6, "rgba(13, 33, 56, 0.85)");
    drawRidge(h * 0.8, h * 0.12, 0.0042, 2.2, "rgba(9, 23, 41, 0.92)");
    drawRidge(h * 0.88, h * 0.08, 0.006, 4.1, "rgba(5, 13, 24, 0.97)");

    const mist = ctx.createLinearGradient(0, h * 0.65, 0, h * 0.92);
    mist.addColorStop(0, "rgba(56, 189, 248, 0)");
    mist.addColorStop(0.55, "rgba(56, 189, 248, 0.08)");
    mist.addColorStop(1, "rgba(7, 13, 24, 0)");
    ctx.fillStyle = mist;
    ctx.fillRect(0, h * 0.65, w, h * 0.27);
  };

  draw();
  window.addEventListener("resize", draw);
}

/* ==================== 啟動器核心邏輯 ==================== */

function activeTier() {
  return state.launcherState.selected_tier || state.hardware?.recommended_tier || "lite";
}

function activeRamMb() {
  return state.launcherState.custom_ram_mb || state.hardware?.recommended_ram_mb || 4096;
}

function sourceLinkLabel(url) {
  const low = String(url || "").toLowerCase();
  if (low.includes("github.com")) return "前往 GitHub 頁面";
  if (low.includes("curseforge.com")) return "前往 CurseForge 頁面";
  if (low.includes("modrinth.com")) return "前往 Modrinth 原頁面";
  return "開啟來源頁面";
}

function computeEnabledSets() {
  const tier = activeTier();
  const opts = state.manifest?.optional_mods || [];
  const optMap = new Map(opts.map((m) => [m.id, m]));
  const userOn = new Set(state.launcherState.user_enabled_ids || []);
  const userOff = new Set(state.launcherState.user_disabled_ids || []);

  const enabled = new Set();
  for (const m of opts) {
    const def = (m.default_enabled_in || []).includes(tier);
    if ((def && !userOff.has(m.id)) || userOn.has(m.id)) {
      enabled.add(m.id);
    }
  }
  const autoReq = new Set();
  const stack = [...enabled];
  while (stack.length) {
    const id = stack.pop();
    const m = optMap.get(id);
    if (!m) continue;
    for (const req of m.requires || []) {
      if (optMap.has(req) && !enabled.has(req)) {
        enabled.add(req);
        autoReq.add(req);
        stack.push(req);
      }
    }
  }
  return { enabled, autoReq };
}

function pendingDiffCount() {
  const opts = state.manifest?.optional_mods || [];
  if (!opts.length) return 0;
  const managed = new Set(state.launcherState.managed_filenames || []);
  const { enabled } = computeEnabledSets();
  let changes = 0;
  for (const m of opts) {
    const shouldHave = enabled.has(m.id);
    const currentlyHave = managed.has(m.filename);
    if (shouldHave !== currentlyHave) changes++;
  }
  return changes;
}

async function persistState() {
  await invoke("save_launcher_state", {
    payload: {
      selected_tier: state.launcherState.selected_tier,
      custom_ram_mb: state.launcherState.custom_ram_mb,
      auto_join: Boolean(state.launcherState.auto_join),
      user_enabled_ids: [...new Set(state.launcherState.user_enabled_ids || [])],
      user_disabled_ids: [...new Set(state.launcherState.user_disabled_ids || [])],
    },
  });
}

function setNotice(elId, msg, kind = "warn") {
  const el = $(elId);
  if (!el) return;
  if (!msg) {
    el.className = "notice hidden";
    el.textContent = "";
    return;
  }
  el.className = `notice notice-${kind}`;
  el.textContent = msg;
}

function switchPage(page) {
  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.page === page);
  });
  document.querySelectorAll(".page").forEach((sec) => {
    sec.classList.toggle("active", sec.id === `page-${page}`);
  });
  if (page === "mods") renderModsPage();
  if (page === "settings") renderSettingsPage();
  if (page === "home") renderHome();
}

function toggleAppearanceDrawer(forceOpen) {
  const drawer = $("appearanceDrawer");
  const shouldOpen =
    typeof forceOpen === "boolean" ? forceOpen : drawer.classList.contains("hidden");
  drawer.classList.toggle("hidden", !shouldOpen);
}

function renderAll() {
  const tier = activeTier();
  const tMeta = TIER_META[tier] || TIER_META.lite;
  const rec = state.hardware?.recommended_tier || "lite";
  $("sidebarTierChip").textContent =
    `目前：${tMeta.label}${state.launcherState.selected_tier ? "（自訂）" : "（推薦）"}`;

  const srcMap = {
    remote: "遠端清單已同步",
    "local-override": "使用本機 manifest.json",
    cache: "離線快取清單",
    "local-draft": "開發模式：draft 清單",
    none: "尚未讀取清單",
  };
  $("manifestSourceLabel").textContent = srcMap[state.manifestSource] || state.manifestSource;
  if (state.manifest) {
    $("sidebarPackVer").textContent =
      `MC ${state.manifest.minecraft_version} · Fabric ${state.manifest.fabric_loader_version}`;
  }

  const diff = pendingDiffCount();
  const badge = $("pendingBadge");
  if (diff > 0 && (state.launcherState.managed_filenames || []).length > 0) {
    badge.textContent = String(diff);
    badge.classList.remove("hidden");
  } else {
    badge.classList.add("hidden");
  }

  renderHome();
  renderModsPage();
  renderSettingsPage();
  if (rec && !state.hardware) return;
}

function renderHome() {
  const hw = state.hardware;
  const tier = activeTier();
  const tMeta = TIER_META[tier] || TIER_META.lite;
  $("homeTierLabel").textContent = tMeta.label;
  if (hw) {
    const vramGb = hw.gpu_vram_mb >= 1024 ? `${(hw.gpu_vram_mb / 1024).toFixed(1)} GB` : `${hw.gpu_vram_mb} MB`;
    $("homeHwSpec").textContent =
      `${hw.gpu_name} · ${(hw.total_ram_mb / 1024).toFixed(0)} GB RAM · 顯存 ${vramGb}`;
  }

  if (state.account) {
    $("homeLoggedOut").classList.add("hidden");
    $("homeLoggedIn").classList.remove("hidden");
    $("accountName").textContent = state.account.username;
    $("accountInitial").textContent = (state.account.username || "W").slice(0, 1).toUpperCase();
    const img = $("accountAvatar");
    img.src = `https://mc-heads.net/avatar/${encodeURIComponent(state.account.uuid)}/48`;
    img.onerror = () => { img.style.display = "none"; };
    img.onload = () => { img.style.display = "block"; };
  } else {
    $("homeLoggedOut").classList.remove("hidden");
    $("homeLoggedIn").classList.add("hidden");
  }

  $("statCoreCount").textContent = state.manifest ? `${state.manifest.core_mods.length} 個` : "—";
  const { enabled } = computeEnabledSets();
  const visibleEnabled = (state.manifest?.optional_mods || []).filter(
    (m) => !m.hidden && enabled.has(m.id)
  ).length;
  $("statOptCount").textContent = state.manifest ? `${visibleEnabled} 個` : "—";
  $("statRam").textContent = `${(activeRamMb() / 1024).toFixed(activeRamMb() % 1024 === 0 ? 0 : 1)} GB`;
  $("statServer").textContent = state.manifest?.auto_join_server || "不自動加入";

  const diff = pendingDiffCount();
  const hasInstalled = (state.launcherState.managed_filenames || []).length > 0;
  const banner = $("homePendingBanner");
  if (state.account && hasInstalled && diff > 0) {
    banner.classList.remove("hidden");
    $("homePendingText").textContent = `已變更 ${diff} 項選用模組設定，按下「開始遊玩」時會自動啟用／停用（缺少時會下載）。`;
  } else {
    banner.classList.add("hidden");
  }

  const btnPlay = $("btnPlay");
  if (btnPlay) {
    if (state.gameRunning) {
      btnPlay.disabled = true;
      btnPlay.textContent = "遊戲執行中...";
    } else if (state.busy) {
      btnPlay.disabled = true;
      btnPlay.textContent = "準備中...";
    } else {
      btnPlay.disabled = !state.manifest;
      btnPlay.textContent = "開始遊玩";
    }
  }
  $("btnLogin").disabled = state.busy;

  if (state.loginError) {
    setNotice("homeNotice", state.loginError, "err");
  } else if (state.manifestError) {
    setNotice("homeNotice", state.manifestError, "err");
  }
}

function platformMeta(source) {
  const s = String(source || "").toLowerCase();
  if (s === "modrinth") return { label: "Modrinth", cls: "src-modrinth" };
  if (s === "curseforge") return { label: "CurseForge", cls: "src-curseforge" };
  if (s === "github") return { label: "GitHub", cls: "src-github" };
  if (s === "prism-index") return { label: "Prism", cls: "src-github" };
  return { label: "未知", cls: "src-unmatched" };
}

function renderIconHtml(mod, extraClass = "") {
  const letter = (mod.name || mod.id || "?").trim().charAt(0).toUpperCase() || "?";
  const cls = extraClass ? `mod-icon-box ${extraClass}` : "mod-icon-box";
  if (mod.icon_url) {
    return `<span class="${cls}"><img src="${esc(mod.icon_url)}" alt="" data-fallback="1" /><span class="mod-icon-fallback hidden">${esc(letter)}</span></span>`;
  }
  return `<span class="${cls}"><span class="mod-icon-fallback">${esc(letter)}</span></span>`;
}

function bindIconFallbacks(container) {
  if (!container) return;
  container.querySelectorAll('img[data-fallback="1"]').forEach((img) => {
    img.addEventListener("error", () => {
      img.classList.add("hidden");
      const fb = img.parentElement?.querySelector(".mod-icon-fallback");
      if (fb) fb.classList.remove("hidden");
    });
  });
}

const MOD_GROUP_ORDER = [
  "核心必裝",
  "Wynncraft 擴充",
  "視角與動作",
  "畫面與氛圍",
  "音效與語音",
  "實用工具",
  "光影與遠景",
];

function visibleAllMods() {
  const core = (state.manifest?.core_mods || [])
    .filter((m) => !m.hidden)
    .map((m) => ({
      key: `core:${m.id}`,
      id: m.id,
      isCore: true,
      name: m.name || m.id || m.filename,
      version: m.version || "",
      icon_url: m.icon_url || "",
      category: m.category || "核心必裝",
      summary: m.summary || "核心必裝模組（無法取消）。",
      description:
        m.description ||
        m.summary ||
        "此為核心必裝模組，為了確保 Wynncraft 與模組環境穩定運作，會自動安裝並保持啟用，無法取消。",
      performance_impact: m.performance_impact || "",
      recommended_min_tier: "",
      default_enabled_in: ["lite", "standard", "ultra"],
      requires: [],
      conflicts_with: [],
      note: m.note || "",
      filename: m.filename || "",
      source: m.source || "",
      modrinth_url: m.modrinth_url || "",
    }));

  const opt = (state.manifest?.optional_mods || [])
    .filter((m) => !m.hidden)
    .map((m) => ({
      key: `opt:${m.id}`,
      id: m.id,
      isCore: false,
      name: m.name || m.id || m.filename,
      version: m.version || "",
      icon_url: m.icon_url || "",
      category: m.category || "視覺與便利",
      summary: m.summary || "",
      description: m.description || m.summary || "",
      performance_impact: m.performance_impact || "low",
      recommended_min_tier: m.recommended_min_tier || "lite",
      default_enabled_in: m.default_enabled_in || [],
      requires: m.requires || [],
      conflicts_with: m.conflicts_with || [],
      note: m.note || "",
      filename: m.filename || "",
      source: m.source || "",
      modrinth_url: m.modrinth_url || "",
    }));

  return [...core, ...opt];
}

function renderModsPage() {
  const mods = visibleAllMods();
  const q = ($("modSearch").value || "").trim().toLowerCase();
  const filterState = $("modStateFilter").value;
  const { enabled } = computeEnabledSets();

  const filtered = mods.filter((m) => {
    const isOn = m.isCore || enabled.has(m.id);
    if (filterState === "required" && !m.isCore) return false;
    if (filterState === "enabled" && !isOn) return false;
    if (filterState === "disabled" && isOn) return false;
    if (q) {
      const hay = `${m.name} ${m.id} ${m.version} ${platformMeta(m.source).label} ${m.filename} ${m.summary} ${m.description} ${m.category} ${m.isCore ? "必裝 核心" : "選用"}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    return true;
  });

  const sortKey = state.modSortKey || "default";
  const sortDir = state.modSortDir === "desc" ? -1 : 1;
  const sortList = (arr) =>
    arr.sort((a, b) => {
      if (sortKey === "default") {
        if (a.isCore !== b.isCore) return a.isCore ? -1 : 1;
        return a.name.localeCompare(b.name, "zh-Hant");
      }
      if (sortKey === "name") {
        return a.name.localeCompare(b.name, "zh-Hant") * sortDir;
      }
      if (sortKey === "version") {
        return (a.version || "").localeCompare(b.version || "", undefined, { numeric: true }) * sortDir;
      }
      if (sortKey === "source") {
        return platformMeta(a.source).label.localeCompare(platformMeta(b.source).label, "en") * sortDir;
      }
      return 0;
    });

  ["name", "version", "source"].forEach((k) => {
    const arrow = $(`sortArrow-${k}`);
    if (!arrow) return;
    arrow.textContent = sortKey === k ? (state.modSortDir === "desc" ? "▼" : "▲") : "";
  });

  const groupMap = new Map();
  for (const m of filtered) {
    const cat = m.isCore ? "核心必裝" : m.category || "實用工具";
    if (!groupMap.has(cat)) groupMap.set(cat, []);
    groupMap.get(cat).push(m);
  }
  const orderedGroups = [];
  for (const cat of MOD_GROUP_ORDER) {
    if (groupMap.has(cat)) {
      orderedGroups.push([cat, sortList(groupMap.get(cat))]);
      groupMap.delete(cat);
    }
  }
  for (const [cat, list] of groupMap.entries()) {
    orderedGroups.push([cat, sortList(list)]);
  }

  const forceExpand = Boolean(q) || filterState !== "all";
  const listEl = $("modsList");
  if (!filtered.length) {
    listEl.innerHTML = `<div class="inspector-empty" style="padding:40px 0">沒有符合條件的模組</div>`;
  } else {
    listEl.innerHTML = orderedGroups
      .map(([cat, groupMods]) => {
        const isCollapsed = !forceExpand && state.collapsedGroups.has(cat);
        const isCoreGroup = cat === "核心必裝";
        const enabledCount = groupMods.filter((m) => m.isCore || enabled.has(m.id)).length;
        const metaText = isCoreGroup
          ? `必裝 ${groupMods.length} 個 · 無法取消`
          : `已啟用 ${enabledCount} / ${groupMods.length}`;
        const headerHtml = `
          <button type="button" class="mod-group-header" data-group="${esc(cat)}">
            <span class="mod-group-left">
              <span class="mod-group-arrow">${isCollapsed ? "▸" : "▾"}</span>
              <span>${esc(cat)}</span>
            </span>
            <span class="mod-group-meta">${esc(metaText)}</span>
          </button>`;
        if (isCollapsed) return headerHtml;

        const rowsHtml = groupMods
          .map((m) => {
            const isOn = m.isCore || enabled.has(m.id);
            const isLocked = m.key === state.lockedModKey;
            const isPreviewing = m.key === state.hoverModKey;
            const coreTag = m.isCore ? `<span class="tag tag-required">必裝</span>` : "";
            const pm = platformMeta(m.source);
            const verText = m.version || "—";
            const toggleHtml = m.isCore
              ? `<span class="toggle-wrap locked" title="必裝模組無法取消"><input type="checkbox" class="mod-check mod-toggle" checked disabled /></span>`
              : `<span class="toggle-wrap"><input type="checkbox" class="mod-check mod-toggle" data-id="${esc(m.id)}" ${isOn ? "checked" : ""} /></span>`;

            return `
              <div class="mod-row ${m.isCore ? "is-core" : ""} ${isLocked ? "selected" : ""} ${isPreviewing ? "previewing" : ""}" data-key="${esc(m.key)}">
                ${toggleHtml}
                <div class="col-center">${renderIconHtml(m)}</div>
                <div class="mod-name-cell">
                  <span class="mod-name" title="${esc(m.name)}">${esc(m.name)}</span>
                  ${coreTag}
                </div>
                <div class="mod-version-cell" title="${esc(verText)}">${esc(verText)}</div>
                <div class="mod-source-cell ${pm.cls}">${esc(pm.label)}</div>
              </div>`;
          })
          .join("");

        return headerHtml + rowsHtml;
      })
      .join("");
    bindIconFallbacks(listEl);
  }

  listEl.querySelectorAll(".mod-group-header").forEach((hdr) => {
    hdr.onclick = () => {
      const cat = hdr.dataset.group;
      if (state.collapsedGroups.has(cat)) {
        state.collapsedGroups.delete(cat);
      } else {
        state.collapsedGroups.add(cat);
      }
      renderModsPage();
    };
  });

  listEl.querySelectorAll(".mod-row").forEach((row) => {
    row.onmouseenter = () => {
      const nextKey = row.dataset.key;
      if (state.hoverModKey !== nextKey) {
        state.hoverModKey = nextKey;
        listEl.querySelectorAll(".mod-row").forEach((el) => {
          el.classList.toggle("previewing", el.dataset.key === nextKey);
        });
      }
      if (!state.lockedModKey) {
        renderModInspector();
      }
    };
    row.onclick = (e) => {
      if (e.target.classList.contains("mod-toggle")) return;
      const nextKey = row.dataset.key;
      state.lockedModKey = state.lockedModKey === nextKey ? null : nextKey;
      listEl.querySelectorAll(".mod-row").forEach((el) => {
        el.classList.toggle("selected", el.dataset.key === state.lockedModKey);
      });
      renderModInspector();
    };
  });

  listEl.querySelectorAll(".mod-toggle:not(:disabled)").forEach((chk) => {
    chk.onchange = async (e) => {
      await toggleOptionalMod(chk.dataset.id, e.target.checked);
    };
  });

  renderModInspector();

  const diff = pendingDiffCount();
  const hasInstalled = (state.launcherState.managed_filenames || []).length > 0;
  const bar = $("modsFloatingBar");
  if (diff > 0 && hasInstalled) {
    bar.classList.remove("hidden");
    $("modsFloatingText").textContent = `已變更 ${diff} 項選用模組 — 回首頁按「開始遊玩」時自動啟用／停用`;
  } else {
    bar.classList.add("hidden");
  }
}

function renderModInspector() {
  const el = $("modInspector");
  const all = visibleAllMods();
  const targetKey = state.lockedModKey || state.hoverModKey;
  const mod = all.find((m) => m.key === targetKey);
  if (!mod) {
    el.innerHTML = `<div class="inspector-empty">將滑鼠移至任意模組查看簡介；點選可鎖定顯示，再次點選取消鎖定。</div>`;
    return;
  }

  const isLocked = state.lockedModKey === mod.key;
  const tier = activeTier();
  const { enabled } = computeEnabledSets();
  const isOn = mod.isCore || enabled.has(mod.id);
  const im = mod.performance_impact ? IMPACT_META[mod.performance_impact] : null;
  const minMeta = mod.recommended_min_tier ? TIER_META[mod.recommended_min_tier] || TIER_META.lite : null;
  const warnTier =
    !mod.isCore && isOn && minMeta && (TIER_META[tier]?.rank ?? 0) < (minMeta.rank ?? 0);
  const pm = platformMeta(mod.source);

  let metaHtml = "";
  if (isLocked) {
    metaHtml += `<span class="tag tag-required">已鎖定</span>`;
  }
  if (mod.isCore) {
    metaHtml += `<span class="tag tag-required">必裝 · 無法取消</span>`;
  } else {
    metaHtml += `<span class="tag">${isOn ? "已啟用" : "未啟用"}</span>`;
  }
  if (mod.version) {
    metaHtml += `<span class="tag">版本：${esc(mod.version)}</span>`;
  }
  metaHtml += `<span class="tag ${pm.cls}">${esc(pm.label)}</span>`;
  if (!(mod.isCore && mod.category === "核心必裝")) {
    metaHtml += `<span class="tag">${esc(mod.category)}</span>`;
  }
  if (im) {
    metaHtml += `<span class="tag ${im.cls}">效能影響：${im.label}</span>`;
  }
  if (!mod.isCore && minMeta) {
    metaHtml += `<span class="tag">建議最低：${minMeta.label}</span>`;
  }

  let html = `
    <div class="inspector-head">
      ${renderIconHtml(mod, "inspector-icon")}
      <div class="inspector-title">${esc(mod.name)}</div>
    </div>
    <div class="inspector-meta">${metaHtml}</div>
    <div class="inspector-desc">${esc(mod.description)}</div>
  `;

  if (mod.isCore) {
    html += `<div class="inspector-box inspector-info">此為核心必裝模組，為了確保 Wynncraft 與模組環境穩定運作，會自動安裝並保持啟用，無法取消。</div>`;
  }
  if (!mod.isCore && !isOn) {
    html += `<div class="inspector-box inspector-info">目前未啟用；關閉時會將檔案改名為 .jar.disabled 停用，不會刪除檔案。</div>`;
  }
  if (warnTier) {
    html += `<div class="inspector-box">提醒：您目前為「${esc(TIER_META[tier].label)}」，啟用此模組可能會掉幀（仍可照常遊玩）。</div>`;
  }
  if (mod.note) {
    html += `<div class="inspector-box">${esc(mod.note)}</div>`;
  }
  if (mod.requires?.length) {
    html += `<div class="inspector-box inspector-info">自動帶入前置套件：${esc(mod.requires.join("、"))}</div>`;
  }
  if (mod.conflicts_with?.length) {
    html += `<div class="inspector-box">可能衝突：${esc(mod.conflicts_with.join("、"))}</div>`;
  }
  if (isLocked) {
    html += `<button class="btn btn-ghost btn-sm" id="btnUnlockMod" style="align-self:flex-start">解除鎖定</button>`;
  }
  if (mod.modrinth_url) {
    html += `<button class="btn btn-ghost btn-sm" id="btnOpenModrinth" style="align-self:flex-start">${esc(sourceLinkLabel(mod.modrinth_url))}</button>`;
  }
  if (mod.filename) {
    html += `<div class="inspector-file">檔案：${esc(mod.filename)}${mod.source ? ` · 平台：${esc(pm.label)}` : ""}</div>`;
  }

  el.innerHTML = html;
  bindIconFallbacks(el);
  const unlockBtn = $("btnUnlockMod");
  if (unlockBtn) {
    unlockBtn.onclick = () => {
      state.lockedModKey = null;
      document.querySelectorAll(".mod-row.selected").forEach((r) => r.classList.remove("selected"));
      renderModInspector();
    };
  }
  const openBtn = $("btnOpenModrinth");
  if (openBtn) {
    openBtn.onclick = () => invoke("open_external_url", { url: mod.modrinth_url });
  }
}

async function toggleOptionalMod(id, nextOn) {
  const tier = activeTier();
  const mod = (state.manifest?.optional_mods || []).find((m) => m.id === id);
  if (!mod) return;
  const isDefault = (mod.default_enabled_in || []).includes(tier);
  const userOn = new Set(state.launcherState.user_enabled_ids || []);
  const userOff = new Set(state.launcherState.user_disabled_ids || []);

  if (nextOn) {
    userOff.delete(id);
    if (!isDefault) userOn.add(id);
    else userOn.delete(id);
  } else {
    userOn.delete(id);
    if (isDefault) userOff.add(id);
    else userOff.delete(id);
  }
  state.launcherState.user_enabled_ids = [...userOn];
  state.launcherState.user_disabled_ids = [...userOff];
  await persistState();
  renderAll();
}

function renderSettingsPage() {
  const hw = state.hardware;
  if (hw) {
    const vramStr = hw.gpu_vram_mb >= 1024 ? `${(hw.gpu_vram_mb / 1024).toFixed(1)} GB` : `${hw.gpu_vram_mb} MB`;
    $("settingsSpecList").innerHTML = `
      <div class="spec-item"><span>處理器</span><strong>${esc(hw.cpu_name)}</strong></div>
      <div class="spec-item"><span>核心數</span><strong>${hw.physical_cores} 實體 / ${hw.logical_threads} 執行緒</strong></div>
      <div class="spec-item"><span>總記憶體</span><strong>${(hw.total_ram_mb / 1024).toFixed(1)} GB</strong></div>
      <div class="spec-item"><span>顯示卡</span><strong>${esc(hw.gpu_name)}</strong></div>
      <div class="spec-item"><span>專用顯存</span><strong>${vramStr}（${hw.has_discrete_gpu ? "獨立顯卡" : "內顯／低顯存"}）</strong></div>
    `;
    $("settingsReason").textContent = `自動推薦「${TIER_META[hw.recommended_tier]?.label}」原因：${hw.reason}`;

    const safeMax = Math.max(4096, Math.min(16384, Math.floor((hw.total_ram_mb - 2048) / 512) * 512));
    const slider = $("ramSlider");
    slider.min = "4096";
    slider.max = String(safeMax);
    const curRam = Math.min(safeMax, activeRamMb());
    slider.value = String(curRam);
    $("ramSliderVal").textContent = `${(curRam / 1024).toFixed(curRam % 1024 === 0 ? 0 : 1)} GB`;
    $("ramAutoHint").textContent = `自動推薦：${(hw.recommended_ram_mb / 1024).toFixed(hw.recommended_ram_mb % 1024 === 0 ? 0 : 1)} GB`;
  }

  const curTier = activeTier();
  $("tierCards").innerHTML = Object.entries(TIER_META)
    .map(([key, meta]) => {
      const isRec = key === hw?.recommended_tier;
      return `
        <button class="tier-option ${key === curTier ? "active" : ""}" data-tier="${key}">
          <div>
            <div class="tier-option-title">${meta.label}${isRec ? " · 推薦" : ""}</div>
            <div class="tier-option-sub">${meta.desc}</div>
          </div>
          <span>${key === curTier ? "已選" : ""}</span>
        </button>`;
    })
    .join("");
  $("tierCards").querySelectorAll(".tier-option").forEach((btn) => {
    btn.onclick = async () => {
      state.launcherState.selected_tier = btn.dataset.tier;
      await persistState();
      renderAll();
    };
  });

  $("chkAutoJoin").checked = Boolean(state.launcherState.auto_join);
  const repairBtn = $("btnRepair");
  if (repairBtn) repairBtn.disabled = state.busy || state.gameRunning;
  const defaultsBtn = $("btnApplyDefaults");
  if (defaultsBtn) defaultsBtn.disabled = state.busy || state.gameRunning;
}

async function handleLogin() {
  state.busy = true;
  state.loginError = null;
  setNotice("homeNotice", "");
  $("btnLogin").textContent = "等待瀏覽器完成登入...";
  $("btnCancelLogin")?.classList.remove("hidden");
  renderHome();
  try {
    state.account = await invoke("login_microsoft");
    state.loginError = null;
  } catch (err) {
    state.loginError = `登入失敗：${err}`;
    console.error("login_microsoft failed:", err);
  } finally {
    state.busy = false;
    $("btnLogin").textContent = "使用 Microsoft 帳號登入";
    $("btnCancelLogin")?.classList.add("hidden");
    renderAll();
  }
}

async function handlePlay() {
  if (state.busy || state.gameRunning) return;
  state.busy = true;
  setNotice("homeNotice", "");
  $("homeLogRow").classList.add("hidden");
  $("progressWrap").classList.remove("hidden");
  $("progressMessage").textContent = "正在準備啟動...";
  $("progressPct").textContent = "0%";
  $("progressFill").style.width = "0%";
  renderHome();

  try {
    const res = await invoke("launch_game");
    state.lastLogPath = res.log_path || "";
    state.gameRunning = true;
    const fresh = await invoke("get_bootstrap_data").catch(() => null);
    if (fresh) {
      state.launcherState = fresh.launcher_state;
      state.gameRunning = Boolean(fresh.game_running);
    }
    $("progressMessage").textContent = "遊戲已啟動，祝冒險愉快！";
    $("progressPct").textContent = "100%";
    $("progressFill").style.width = "100%";
    if (res.warnings?.length) {
      setNotice("homeNotice", res.warnings.join("\n"), "warn");
    }
  } catch (err) {
    setNotice("homeNotice", `啟動失敗：${err}`, "err");
    $("progressWrap").classList.add("hidden");
  } finally {
    state.busy = false;
    renderAll();
  }
}

function bindAppearanceEvents() {
  $("btnToggleAppearance").onclick = () => toggleAppearanceDrawer();
  $("btnOpenAppearanceFromSettings").onclick = () => toggleAppearanceDrawer(true);
  $("btnCloseAppearance").onclick = () => toggleAppearanceDrawer(false);

  $("btnUploadBg").onclick = () => $("bgFileInput").click();
  $("bgFileInput").onchange = async (e) => {
    await handleImageFiles(e.target.files);
    e.target.value = "";
  };
  $("btnClearBg").onclick = async () => {
    await dbClearSlides();
    await loadSavedBackgrounds();
    $("themeStatus").textContent = BUILTIN_BG_SLIDES.length
  ? "已恢復內建背景截圖。"
  : "已恢復預設風景背景。";
  };

  $("chkBgZoom").onchange = (e) => {
    state.theme.bgZoom = e.target.checked;
    renderTheme();
    applyZoomToVisibleSlide();
    saveTheme();
  };
  $("rngSlideSec").oninput = (e) => {
    state.theme.slideSec = Number(e.target.value);
    $("valSlideSec").textContent = `${state.theme.slideSec} 秒`;
  };
  $("rngSlideSec").onchange = () => {
    saveTheme();
    restartSlideshowTimer();
  };

  document.querySelectorAll("#segNavPos .seg-btn").forEach((b) => {
    b.onclick = () => {
      state.theme.navPos = b.dataset.nav;
      renderTheme();
      saveTheme();
    };
  });
  document.querySelectorAll("#segDockPos .seg-btn").forEach((b) => {
    b.onclick = () => {
      state.theme.dockPos = b.dataset.dock;
      renderTheme();
      saveTheme();
    };
  });

  $("rngGlassOpacity").oninput = (e) => {
    state.theme.glassOpacity = Number(e.target.value);
    renderTheme();
  };
  $("rngGlassOpacity").onchange = saveTheme;

  $("rngGlassBlur").oninput = (e) => {
    state.theme.glassBlur = Number(e.target.value);
    renderTheme();
  };
  $("rngGlassBlur").onchange = saveTheme;

  $("rngBgDim").oninput = (e) => {
    state.theme.bgDim = Number(e.target.value);
    renderTheme();
  };
  $("rngBgDim").onchange = saveTheme;

  document.querySelectorAll(".swatch").forEach((s) => {
    s.onclick = () => {
      state.theme.accent = s.dataset.color;
      renderTheme();
      saveTheme();
    };
  });
  $("accentPicker").oninput = (e) => {
    state.theme.accent = e.target.value;
    renderTheme();
  };
  $("accentPicker").onchange = saveTheme;

  $("btnApplyJson").onclick = () => {
    try {
      const parsed = JSON.parse(($("layoutJsonBox").value || "").trim());
      applyThemeObject(parsed, true);
      $("themeStatus").textContent = "已套用 JSON 版面設定！";
    } catch {
      $("themeStatus").textContent = "JSON 格式無效，請確認完整複製。";
    }
  };
  $("btnCopyJson").onclick = async () => {
    const text = JSON.stringify(state.theme, null, 2);
    $("layoutJsonBox").value = text;
    try {
      await navigator.clipboard.writeText(text);
      $("themeStatus").textContent = "已複製目前設定 JSON。";
    } catch {
      $("themeStatus").textContent = "已填入上方文字框，請按 Ctrl+C 複製。";
    }
  };
  $("btnResetTheme").onclick = () => {
    state.theme = { ...DEFAULT_THEME };
    renderTheme();
    applyZoomToVisibleSlide();
    restartSlideshowTimer();
    saveTheme();
    $("themeStatus").textContent = "已重設為預設外觀。";
  };

  // 全視窗拖曳加入背景截圖（Tauri v2 需在 tauri.conf.json 視窗設定加上 "dragDropEnabled": false）
  let dragDepth = 0;
  window.addEventListener("dragenter", (e) => {
    if (!e.dataTransfer?.types?.includes("Files")) return;
    e.preventDefault();
    dragDepth++;
    $("dropOverlay").classList.remove("hidden");
  });
  window.addEventListener("dragover", (e) => {
    if (!e.dataTransfer?.types?.includes("Files")) return;
    e.preventDefault();
  });
  window.addEventListener("dragleave", () => {
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) $("dropOverlay").classList.add("hidden");
  });
  window.addEventListener("drop", async (e) => {
    e.preventDefault();
    dragDepth = 0;
    $("dropOverlay").classList.add("hidden");
    if (e.dataTransfer?.files?.length) {
      await handleImageFiles(e.dataTransfer.files);
      toggleAppearanceDrawer(true);
    }
  });
}

function bindEvents() {
  bindAppearanceEvents();

  document.querySelectorAll(".nav-btn").forEach((btn) => {
    btn.onclick = () => switchPage(btn.dataset.page);
  });
  $("btnLogin").onclick = handleLogin;
  const cancelBtn = $("btnCancelLogin");
  if (cancelBtn) {
    cancelBtn.onclick = () => invoke("cancel_login_microsoft");
  }
  $("btnPlay").onclick = handlePlay;
  $("btnGoMods").onclick = () => switchPage("mods");
  $("btnBackToHome").onclick = () => switchPage("home");
  $("modSearch").oninput = renderModsPage;
  $("modStateFilter").onchange = renderModsPage;
  document.querySelectorAll(".col-sort").forEach((btn) => {
    btn.onclick = () => {
      const key = btn.dataset.sort;
      if (state.modSortKey !== key) {
        state.modSortKey = key;
        state.modSortDir = "asc";
      } else if (state.modSortDir === "asc") {
        state.modSortDir = "desc";
      } else {
        state.modSortKey = "default";
        state.modSortDir = "asc";
      }
      renderModsPage();
    };
  });
  $("btnOpenLogFromHome").onclick = () => invoke("open_data_folder", { kind: "logs" });

  $("btnRevertMods").onclick = async () => {
    state.launcherState.user_enabled_ids = [];
    state.launcherState.user_disabled_ids = [];
    await persistState();
    renderAll();
  };

  $("btnUseAutoTier").onclick = async () => {
    state.launcherState.selected_tier = null;
    await persistState();
    renderAll();
  };

  $("ramSlider").oninput = (e) => {
    const mb = Number(e.target.value);
    $("ramSliderVal").textContent = `${(mb / 1024).toFixed(mb % 1024 === 0 ? 0 : 1)} GB`;
  };
  $("ramSlider").onchange = async (e) => {
    state.launcherState.custom_ram_mb = Number(e.target.value);
    await persistState();
    renderHome();
  };
  $("btnResetRam").onclick = async () => {
    state.launcherState.custom_ram_mb = null;
    await persistState();
    renderAll();
  };

  $("chkAutoJoin").onchange = async (e) => {
    state.launcherState.auto_join = e.target.checked;
    await persistState();
    renderHome();
  };

  document.querySelectorAll("[data-folder]").forEach((btn) => {
    btn.onclick = () => invoke("open_data_folder", { kind: btn.dataset.folder });
  });

  $("btnRefreshManifest").onclick = async () => {
    try {
      const [mf, src] = await invoke("refresh_manifest");
      state.manifest = mf;
      state.manifestSource = src;
      state.manifestError = null;
      setNotice("settingsNotice", "模組清單已更新完成。", "ok");
      renderAll();
    } catch (err) {
      setNotice("settingsNotice", `重新讀取失敗：${err}`, "err");
    }
  };

  $("btnApplyDefaults").onclick = async () => {
    if (state.busy || state.gameRunning) return;
    if (!confirm("將把目前的 options.txt 與相關設定檔備份為 .bak 後套用啟動器預設按鍵與設定，確定要繼續嗎？")) {
      return;
    }
    state.busy = true;
    renderSettingsPage();
    setNotice("settingsNotice", "正在套用啟動器預設按鍵與設定...", "ok");
    try {
      const count = await invoke("reset_default_configs");
      setNotice("settingsNotice", `已成功套用 ${count} 項預設按鍵與設定（原檔已備份為 .bak）。`, "ok");
    } catch (err) {
      setNotice("settingsNotice", `套用預設設定失敗：${err}`, "err");
    } finally {
      state.busy = false;
      renderSettingsPage();
    }
  };

  $("btnRepair").onclick = async () => {
    if (state.busy || state.gameRunning) return;
    setNotice("settingsNotice", "正在校驗並修復所有檔案，請稍候...", "ok");
    switchPage("home");
    $("progressWrap").classList.remove("hidden");
    state.busy = true;
    renderAll();
    try {
      const warnings = await invoke("repair_instance");
      setNotice("settingsNotice", warnings.length ? `修復完成，但有提醒：\n${warnings.join("\n")}` : "所有檔案校驗與修復完成。", "ok");
      setNotice("homeNotice", warnings.length ? warnings.join("\n") : "檔案修復完成，可以開始遊玩！", "ok");
    } catch (err) {
      setNotice("homeNotice", `修復失敗：${err}`, "err");
      setNotice("settingsNotice", `修復失敗：${err}`, "err");
    } finally {
      state.busy = false;
      renderAll();
    }
  };

  $("btnLogout").onclick = async () => {
    try {
      await invoke("logout_microsoft");
      state.account = null;
      state.loginError = null;
      setNotice("settingsNotice", "已登出 Microsoft 帳號。", "ok");
      switchPage("home");
    } catch (err) {
      setNotice("settingsNotice", `登出失敗：${err}`, "err");
    }
  };
}

async function init() {
  startDefaultBackdrop();
  loadTheme();
  renderTheme();
  bindEvents();
  loadSavedBackgrounds();

  await listenEvent("install-progress", (e) => {
    const p = e.payload;
    if (!p) return;
    $("progressWrap").classList.remove("hidden");
    $("progressMessage").textContent = p.message || "處理中...";
    const pct = Math.round(p.percent || 0);
    $("progressPct").textContent = `${pct}%`;
    $("progressFill").style.width = `${pct}%`;
  });

  await listenEvent("game-exited", (e) => {
    const { code } = e.payload || {};
    state.gameRunning = false;
    if (code !== null && code !== undefined && code !== 0) {
      setNotice("homeNotice", `遊戲異常結束（代碼 ${code}），可點下方按鈕查看啟動日誌。`, "err");
      $("homeLogRow").classList.remove("hidden");
    } else {
      $("progressWrap").classList.add("hidden");
    }
    renderHome();
    const repairBtn = $("btnRepair");
    if (repairBtn) repairBtn.disabled = state.busy || state.gameRunning;
    const defaultsBtn = $("btnApplyDefaults");
    if (defaultsBtn) defaultsBtn.disabled = state.busy || state.gameRunning;
  });

  try {
    const data = await invoke("get_bootstrap_data");
    state.hardware = data.hardware;
    state.manifest = data.manifest;
    state.manifestSource = data.manifest_source;
    state.manifestError = data.manifest_error;
    state.launcherState = data.launcher_state;
    state.account = data.account;
    state.gameRunning = Boolean(data.game_running);
    renderAll();

    if (!state.account) {
      const autoAcc = await invoke("try_auto_login").catch(() => null);
      if (autoAcc) {
        state.account = autoAcc;
        renderHome();
      }
    }
  } catch (err) {
    setNotice("homeNotice", `初始化失敗：${err}`, "err");
  }
}

init();