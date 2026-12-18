const { invoke } = window.__TAURI__.core;
const dialog = window.__TAURI__.dialog;

const state = {
  view: "lcd", // "lcd" | "rgb" | "settings"
  lastMainView: "lcd",
  sidebarCollapsed: true,
  canvasMode: false,
  lcdConnected: false,
  lcdActive: false,
  lcdActiveLabel: "",
  lcdMode: "image", // "image" | "gif" | "video" | "monitor" | "pet"
  lcdWidth: 240,
  lcdHeight: 320,
  rotate: 0,
  fit: "cover",
  zoom: 1.0,
  panX: 0.0,
  panY: 0.0,
  selectedFile: "",
  monitors: [],
  vdd: { installed: false, enabled: false },
  rgbDevices: [],
  rgbStates: {},
  rgbTarget: "all",
  rgbMode: "static",
  rgbHex: "#00E5FF",
  rgbBrightness: 80,
  rgbSpeed: 1,
  petConfig: {
    provider: "openrouter",
    base_url: "https://openrouter.ai/api/v1/chat/completions",
    api_key: "",
    model: "google/gemini-2.0-flash-001",
    detect_games: true,
    pet_id: "cat",
    pets: [
      {
        id: "cat",
        name: "Gatito",
        personality: "un gatito tierno, curioso y dormilón",
        builtin_kind: "cat",
        custom_sprites: {},
        app_rules: [],
        layout: { offset_x: 0, offset_y: 0, scale: 1.0 },
      },
    ],
    custom_sprites: {},
    app_rules: [],
    layout: { offset_x: 0, offset_y: 0, scale: 1.0 },
  },
  presets: [],
  activePresetId: null,
  pendingRuleSprite: null,
  pendingNewPetSprite: null,
  pendingNewPetAvatar: null,
};

const $ = (id) => document.getElementById(id);

function pushLog(msg, isError = false) {
  const consoleEl = $("log-console");
  if (!consoleEl) return;
  const now = new Date().toLocaleTimeString("es-ES", { hour12: false });
  const row = document.createElement("div");
  row.className = `log-entry ${isError ? "err" : ""}`;
  const timeEl = document.createElement("span");
  timeEl.className = "log-time";
  timeEl.textContent = `[${now}]`;
  const msgEl = document.createElement("span");
  msgEl.textContent = String(msg);
  row.appendChild(timeEl);
  row.appendChild(msgEl);
  consoleEl.prepend(row);
}

function setFeedback(msg, isError = false) {
  const el = $("feedback-line");
  el.textContent = isError
    ? "Algo ha salido mal, para ver más información revisa los logs."
    : msg;
  el.classList.toggle("error", isError);
  pushLog(msg, isError);
}

function setLiveBadge(active, label = "En vivo") {
  state.lcdActive = Boolean(active);
  state.lcdActiveLabel = label;
  const showBadge = state.lcdActive && state.view === "lcd";
  $("live-badge").classList.toggle("hidden", !showBadge);
  $("live-badge-text").textContent = label;
  $("btn-stop").classList.toggle("hidden", !showBadge);
}

async function persistUiPrefs() {
  try {
    await invoke("save_ui_prefs", {
      prefs: {
        rotate: state.rotate,
        fit: state.fit,
        sidebar_collapsed: state.sidebarCollapsed,
      },
    });
  } catch (_) {}
}

function switchView(view) {
  if (view === "lcd" || view === "rgb") state.lastMainView = view;
  state.view = view;
  document.querySelectorAll(".nav-item").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.view === view);
  });

  const isMain = view === "lcd" || view === "rgb";
  $("main-content-grid").classList.toggle("hidden", !isMain);
  $("view-settings").classList.toggle("hidden", view !== "settings");
  $("topbar-actions").classList.toggle("hidden", !isMain);
  if (window.RamScene3D && window.RamScene3D.setActive) {
    window.RamScene3D.setActive(view === "rgb");
  }
  if (window.PetPreview) {
    window.PetPreview.setActive(view === "lcd" && state.lcdMode === "pet");
  }

  if (view === "lcd") {
    $("inspector-lcd").classList.remove("hidden");
    $("inspector-rgb").classList.add("hidden");
    $("preview-lcd").classList.remove("hidden");
    $("preview-rgb").classList.add("hidden");
    $("btn-test-pattern").classList.remove("hidden");
    $("btn-canvas-mode").classList.toggle("hidden", state.lcdMode !== "image" && state.lcdMode !== "gif" && state.lcdMode !== "pet");
    $("live-badge").classList.toggle("hidden", !state.lcdActive);
    $("btn-stop").classList.toggle("hidden", !state.lcdActive);
    $("btn-primary-label").textContent = "Aplicar en pantalla";
    $("stage-meta").textContent = `Panel LCD USB · ${state.lcdWidth}×${state.lcdHeight}`;
  } else if (view === "rgb") {
    $("inspector-lcd").classList.add("hidden");
    $("inspector-rgb").classList.remove("hidden");
    $("preview-lcd").classList.add("hidden");
    $("preview-rgb").classList.remove("hidden");
    $("btn-test-pattern").classList.add("hidden");
    $("btn-canvas-mode").classList.add("hidden");
    $("live-badge").classList.add("hidden");
    $("btn-stop").classList.add("hidden");
    $("btn-primary-label").textContent = "Aplicar RGB";
    const activeDev = state.rgbDevices.find((d) => d.id === state.rgbTarget);
    $("stage-meta").textContent = activeDev
      ? activeDev.name
      : `Todos los dispositivos RGB (${state.rgbDevices.length})`;
    setTimeout(() => {
      if (window.RamScene3D) {
        window.RamScene3D.resize();
        syncRam3D();
      }
    }, 30);
  } else if (view === "settings") {
    renderLogsHardware();
  }
}

function setLcdMode(mode) {
  state.lcdMode = mode;
  document.querySelectorAll("#lcd-mode-grid .mode-btn").forEach((btn) => {
    btn.classList.toggle("active", btn.dataset.mode === mode);
  });

  const supportsCanvas = mode === "image" || mode === "gif" || mode === "pet";
  $("section-file").classList.toggle("hidden", mode === "monitor" || mode === "pet");
  $("section-gif").classList.toggle("hidden", mode !== "gif");
  $("section-video").classList.toggle("hidden", mode !== "video");
  $("section-monitor").classList.toggle("hidden", mode !== "monitor");
  $("section-pet").classList.toggle("hidden", mode !== "pet");
  $("section-crop-fit").classList.toggle("hidden", mode !== "image" && mode !== "gif");
  $("btn-canvas-mode").classList.toggle("hidden", !supportsCanvas || state.view !== "lcd");
  if (!supportsCanvas) setCanvasMode(false);

  if (mode === "monitor") {
    $("lcd-empty").classList.add("hidden");
    $("lcd-preview-img").classList.add("hidden");
    $("lcd-preview-pet").classList.add("hidden");
    $("lcd-preview-pet-sprite").classList.add("hidden");
    $("lcd-preview-monitor").classList.remove("hidden");
    if (window.PetPreview) window.PetPreview.setActive(false);
    updateMonitorPreviewText();
  } else if (mode === "pet") {
    $("lcd-empty").classList.add("hidden");
    $("lcd-preview-img").classList.add("hidden");
    $("lcd-preview-monitor").classList.add("hidden");
    syncPetSpritePreview(state.petCurrentEmotion || "sleep");
    syncPetState();
  } else {
    $("lcd-preview-monitor").classList.add("hidden");
    $("lcd-preview-pet").classList.add("hidden");
    $("lcd-preview-pet-sprite").classList.add("hidden");
    if (window.PetPreview) window.PetPreview.setActive(false);
    if (!state.selectedFile) $("lcd-empty").classList.remove("hidden");
    else if (mode === "image" || mode === "gif") $("lcd-preview-img").classList.remove("hidden");
  }
}

function setCanvasMode(enabled) {
  state.canvasMode = enabled;
  $("btn-canvas-mode").classList.toggle("active", enabled);
  $("btn-canvas-label").textContent = enabled ? "Salir" : "Editar";
  $("lcd-bezel").classList.toggle("canvas-active", enabled);
  $("canvas-grid-overlay").classList.toggle("hidden", !enabled);
  $("canvas-toolbar").classList.toggle("hidden", !enabled);
}

function updateMonitorPreviewText() {
  const idx = Number($("monitor-select").value || 0);
  const mon = state.monitors[idx];
  if (mon) {
    $("monitor-preview-name").textContent = `${mon.name} (${mon.width}×${mon.height})`;
    $("monitor-preview-sub").textContent = `Captura a ${$("monitor-fps").value} FPS`;
  }
}

function setRotation(deg, save = true) {
  const norm = ((deg % 360) + 360) % 360;
  state.rotate = norm;
  $("rotate-select").value = String(norm);
  const isLandscape = norm === 90 || norm === 270;
  $("lcd-bezel").classList.toggle("landscape", isLandscape);
  updateImagePreviewTransform();
  if (save) persistUiPrefs();
}

function updateImagePreviewTransform() {
  const img = $("lcd-preview-img");
  $("canvas-zoom-label").textContent = `${state.zoom.toFixed(2).replace(/\.00$/, ".0")}×`;
  if (img.classList.contains("hidden") || !img.naturalWidth || !img.naturalHeight) return;

  const screen = $("lcd-screen");
  const dw = screen.clientWidth || (state.rotate === 90 || state.rotate === 270 ? 280 : 210);
  const dh = screen.clientHeight || (state.rotate === 90 || state.rotate === 270 ? 210 : 280);
  const sw = img.naturalWidth;
  const sh = img.naturalHeight;

  let scaledW = dw * state.zoom;
  let scaledH = dh * state.zoom;
  if (state.fit === "cover") {
    const scale = Math.max(dw / sw, dh / sh) * state.zoom;
    scaledW = sw * scale;
    scaledH = sh * scale;
  } else if (state.fit === "contain") {
    const scale = Math.min(dw / sw, dh / sh) * state.zoom;
    scaledW = sw * scale;
    scaledH = sh * scale;
  }

  const maxShiftX = Math.abs(scaledW - dw) / 2;
  const maxShiftY = Math.abs(scaledH - dh) / 2;
  const tx = state.panX * maxShiftX;
  const ty = state.panY * maxShiftY;

  img.style.width = `${scaledW}px`;
  img.style.height = `${scaledH}px`;
  img.style.transform = `translate(-50%, -50%) translate(${tx}px, ${ty}px)`;
}

function getTransformPayload() {
  return {
    fit: state.fit,
    zoom: state.zoom,
    pan_x: state.panX,
    pan_y: state.panY,
    rotate: state.rotate,
  };
}

function hexToRgb(hex) {
  const clean = hex.replace("#", "").trim();
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
  return {
    r: parseInt(clean.slice(0, 2), 16),
    g: parseInt(clean.slice(2, 4), 16),
    b: parseInt(clean.slice(4, 6), 16),
  };
}

function syncRam3D() {
  if (!window.RamScene3D) return;
  const fury = state.rgbDevices.find((d) => d.id === "fury:smbus");
  const count = fury ? Math.max(1, fury.zones.length - 1) : 2;
  const isFans = state.rgbTarget !== "fury:smbus" && state.rgbTarget !== "all";

  // Determinar si estamos editando RAM 1, RAM 2 o Ambas
  let activeIndex = -1;
  if (state.rgbTarget === "fury:smbus") {
    const zVal = $("rgb-zone-select").value || "";
    const m = zVal.match(/^RAM\s+(\d+)/i);
    if (m) activeIndex = Math.max(0, Number(m[1]) - 1);
  }

  window.RamScene3D.update({
    kind: isFans ? "fans" : "ram",
    count,
    activeIndex,
    hex: state.rgbHex,
    brightness: state.rgbBrightness,
    mode: state.rgbMode,
    speed: state.rgbSpeed,
  });

  if (isFans) {
    const dev = state.rgbDevices.find((d) => d.id === state.rgbTarget);
    const zVal = $("rgb-zone-select").value || "Todas las zonas";
    $("rgb-rig-caption").textContent = `${dev ? dev.name : "Ventiladores ARGB"} · ${zVal}`;
  } else if (activeIndex === -1) {
    $("rgb-rig-caption").textContent = `${count}× Memoria RAM DDR5 RGB · Aplicando a todas`;
  } else {
    $("rgb-rig-caption").textContent = `Editando RAM ${activeIndex + 1} de ${count}`;
  }
}

function rgbToHex(r, g, b) {
  const h = (n) => Math.max(0, Math.min(255, Number(n) || 0)).toString(16).padStart(2, "0");
  return `#${h(r)}${h(g)}${h(b)}`.toUpperCase();
}

function setRgbModeUi(mode) {
  state.rgbMode = mode || "static";
  const options = document.querySelectorAll("#rgb-mode-menu .custom-select-option");
  let activeOpt = null;
  options.forEach((opt) => {
    const isMatch = opt.dataset.rgbMode === state.rgbMode;
    opt.classList.toggle("active", isMatch);
    if (isMatch) activeOpt = opt;
  });
  if (activeOpt) {
    $("rgb-mode-current").innerHTML = activeOpt.innerHTML;
  }
}

function applyRgbStateToUi(devId) {
  const st = state.rgbStates[devId] || (devId === "all" ? state.rgbStates["fury:smbus"] : null);
  if (!st) {
    syncRam3D();
    return;
  }
  setRgbModeUi(st.effect || "static");
  if (st.effect !== "off" && (st.r || st.g || st.b)) {
    state.rgbHex = rgbToHex(st.r, st.g, st.b);
  }
  state.rgbBrightness = typeof st.brightness === "number" ? st.brightness : 80;
  state.rgbSpeed = typeof st.speed === "number" ? st.speed : 1;

  $("rgb-hex").value = state.rgbHex;
  $("rgb-picker").value = state.rgbHex;
  document.querySelectorAll("#rgb-swatches .swatch").forEach((b) =>
    b.classList.toggle("active", (b.dataset.hex || "").toUpperCase() === state.rgbHex)
  );
  $("rgb-brightness").value = String(state.rgbBrightness);
  $("rgb-brightness-val").textContent = `${state.rgbBrightness}%`;
  $("rgb-speed").value = String(state.rgbSpeed);
  $("rgb-speed-val").textContent = ["Baja", "Media", "Alta"][state.rgbSpeed] || "Media";
  syncRam3D();
}

function populateZoneSelect() {
  const zSel = $("rgb-zone-select");
  const zSec = $("section-rgb-zone");
  const dev = state.rgbDevices.find((d) => d.id === state.rgbTarget);
  if (!dev || !dev.zones || dev.zones.length === 0) {
    zSec.classList.add("hidden");
    zSel.innerHTML = "";
    syncRam3D();
    return;
  }
  zSec.classList.remove("hidden");
  zSel.innerHTML = "";
  dev.zones.forEach((z) => {
    const opt = document.createElement("option");
    opt.value = z;
    opt.textContent = z;
    zSel.appendChild(opt);
  });
  syncRam3D();
}

function renderDevicesStrip() {
  const strip = $("devices-strip");
  strip.innerHTML = "";

  if (state.lcdConnected) {
    const lcdBtn = document.createElement("button");
    lcdBtn.type = "button";
    lcdBtn.className = `device-item ${state.view === "lcd" ? "active" : ""}`;
    lcdBtn.innerHTML = `
      <span class="device-name">Pantalla LCD USB</span>
      <span class="device-sub">${state.lcdWidth}×${state.lcdHeight} · Conectada</span>
    `;
    lcdBtn.addEventListener("click", () => {
      switchView("lcd");
      renderDevicesStrip();
    });
    strip.appendChild(lcdBtn);
  }

  for (const dev of state.rgbDevices) {
    const btn = document.createElement("button");
    btn.type = "button";
    const isActive = state.view === "rgb" && state.rgbTarget === dev.id;
    btn.className = `device-item ${isActive ? "active" : ""}`;
    btn.innerHTML = `
      <span class="device-name">${dev.name}</span>
      <span class="device-sub">${dev.protocol} · ${dev.bus}</span>
    `;
    btn.addEventListener("click", () => {
      state.rgbTarget = dev.id;
      $("rgb-target-select").value = dev.id;
      populateZoneSelect();
      applyRgbStateToUi(dev.id);
      switchView("rgb");
      renderDevicesStrip();
    });
    strip.appendChild(btn);
  }
}

function renderLogsHardware() {
  const list = $("logs-hw-list");
  if (!list) return;
  list.innerHTML = "";

  const items = [
    {
      ok: state.lcdConnected,
      name: "Pantalla LCD USB",
      meta: state.lcdConnected ? `${state.lcdWidth}×${state.lcdHeight} · USB HID` : "Desconectada",
    },
    ...state.rgbDevices.map((d) => ({
      ok: true,
      name: d.name,
      meta: `${d.protocol} · ${d.bus}`,
    })),
    {
      ok: state.vdd.enabled,
      name: "Monitor secundario virtual",
      meta: !state.vdd.installed ? "No instalado" : state.vdd.enabled ? "Activo" : "Desactivado",
    },
  ];

  items.forEach((it) => {
    const card = document.createElement("div");
    card.className = "hw-item";
    card.innerHTML = `
      <span class="dot ${it.ok ? "ok" : ""}"></span>
      <div class="hw-item-info">
        <span class="hw-item-name">${it.name}</span>
        <span class="hw-item-meta">${it.meta}</span>
      </div>
    `;
    list.appendChild(card);
  });
}

async function refreshVddAndMonitors(selectSecondary = false) {
  try {
    state.vdd = await invoke("vdd_status");
    const lbl = $("vdd-state-label");
    const btn = $("btn-vdd-action");
    if (!state.vdd.installed) {
      lbl.textContent = "No instalado";
      btn.textContent = "Crear monitor virtual";
    } else if (state.vdd.enabled) {
      lbl.textContent = "Activo";
      btn.textContent = "Desactivar monitor virtual";
    } else {
      lbl.textContent = "Desactivado";
      btn.textContent = "Activar monitor virtual";
    }
  } catch (_) {}

  try {
    state.monitors = await invoke("list_monitors");
    const sel = $("monitor-select");
    sel.innerHTML = "";
    let secondaryIdx = null;
    state.monitors.forEach((m) => {
      const opt = document.createElement("option");
      opt.value = m.index;
      opt.textContent = `[${m.index}] ${m.name} (${m.width}×${m.height})${m.is_primary ? " · Principal" : ""}`;
      sel.appendChild(opt);
      if (!m.is_primary && secondaryIdx === null) secondaryIdx = m.index;
    });
    if (selectSecondary && secondaryIdx !== null) sel.value = String(secondaryIdx);
    updateMonitorPreviewText();
  } catch (_) {}
}

async function refreshStatus() {
  const refBtn = $("btn-refresh-devices");
  const refBtn2 = $("btn-refresh-logs");
  refBtn.classList.add("spinning");
  if (refBtn2) refBtn2.classList.add("spinning");

  try {
    const status = await invoke("get_lcd_status");
    state.lcdConnected = status.connected;
    if (status.connected) {
      if (status.device) {
        state.lcdWidth = status.device.width;
        state.lcdHeight = status.device.height;
      }
      setLiveBadge(Boolean(status.active_mode), status.active_mode || "En vivo");
      pushLog("Pantalla LCD USB conectada.");
    } else {
      setLiveBadge(false);
      pushLog(status.error || "Pantalla LCD no detectada.", true);
    }
  } catch (err) {
    state.lcdConnected = false;
    pushLog(String(err), true);
  }

  const lcdNavBtn = document.querySelector('.nav-item[data-view="lcd"]');
  if (lcdNavBtn) lcdNavBtn.classList.toggle("hidden", !state.lcdConnected);
  if (!state.lcdConnected && state.view === "lcd") {
    switchView("rgb");
  }

  await refreshVddAndMonitors(false);

  try {
    state.rgbDevices = await invoke("rgb_discover");
    const tSel = $("rgb-target-select");
    tSel.innerHTML = `<option value="all">Todos los dispositivos RGB (${state.rgbDevices.length})</option>`;
    state.rgbDevices.forEach((dev) => {
      const opt = document.createElement("option");
      opt.value = dev.id;
      opt.textContent = `${dev.name} (${dev.protocol})`;
      tSel.appendChild(opt);
    });

    const def = state.rgbDevices.find((d) => d.default_selected) || state.rgbDevices[0];
    if (def && !state.rgbDevices.some((d) => d.id === state.rgbTarget)) {
      state.rgbTarget = def.id;
    }
    tSel.value = state.rgbTarget;
    populateZoneSelect();
    try {
      state.rgbStates = await invoke("rgb_get_state");
    } catch (_) {}
    applyRgbStateToUi(state.rgbTarget);
    pushLog(`Detectados ${state.rgbDevices.length} dispositivos RGB nativos.`);
  } catch (err) {
    state.rgbDevices = [];
    pushLog(String(err), true);
  }

  try {
    const enabled = await invoke("get_autostart");
    $("chk-autostart").checked = Boolean(enabled);
  } catch (_) {}

  renderDevicesStrip();
  renderLogsHardware();
  refBtn.classList.remove("spinning");
  if (refBtn2) refBtn2.classList.remove("spinning");
}

async function browseFile() {
  const filters =
    state.lcdMode === "gif"
      ? [{ name: "GIF animado", extensions: ["gif"] }]
      : state.lcdMode === "video"
        ? [{ name: "Video", extensions: ["mp4", "webm", "mkv", "mov", "avi"] }]
        : [{ name: "Imagen", extensions: ["png", "jpg", "jpeg", "webp"] }];

  const selected = await dialog.open({ multiple: false, filters });
  if (typeof selected === "string" && selected.length > 0) {
    state.selectedFile = selected;
    $("file-path-input").value = selected;
    if (state.lcdMode === "image" || state.lcdMode === "gif") {
      const imgEl = $("lcd-preview-img");
      imgEl.onload = () => updateImagePreviewTransform();
      imgEl.src = window.__TAURI__.core.convertFileSrc(selected);
      imgEl.classList.remove("hidden");
      $("lcd-empty").classList.add("hidden");
    } else {
      $("lcd-preview-img").classList.add("hidden");
      $("lcd-empty").classList.remove("hidden");
      $("lcd-empty").querySelector(".lcd-empty-hint").textContent = selected.split("\\").pop();
    }
  }
}

async function applyPrimaryAction() {
  if (state.view === "lcd") {
    try {
      if (state.lcdMode === "image") {
        if (!state.selectedFile) return setFeedback("Selecciona una imagen primero.");
        await invoke("lcd_show_image", {
          path: state.selectedFile,
          width: state.lcdWidth,
          height: state.lcdHeight,
          transform: getTransformPayload(),
        });
        setLiveBadge(true, "Imagen");
        setFeedback("Imagen aplicada en la pantalla.");
      } else if (state.lcdMode === "gif") {
        if (!state.selectedFile) return setFeedback("Selecciona un GIF primero.");
        await invoke("lcd_play_gif", {
          path: state.selectedFile,
          width: state.lcdWidth,
          height: state.lcdHeight,
          transform: getTransformPayload(),
          speed: Number($("gif-speed").value),
        });
        setLiveBadge(true, "GIF");
        setFeedback("Reproduciendo GIF en bucle.");
      } else if (state.lcdMode === "video") {
        if (!state.selectedFile) return setFeedback("Selecciona un video primero.");
        await invoke("lcd_play_video", {
          path: state.selectedFile,
          width: state.lcdWidth,
          height: state.lcdHeight,
          rotate: state.rotate,
          fps: Number($("video-fps").value),
          loopVideo: $("video-loop").checked,
        });
        setLiveBadge(true, "Video");
        setFeedback("Reproduciendo video en la pantalla.");
      } else if (state.lcdMode === "monitor") {
        const cropEnabled = $("monitor-crop-enabled").checked;
        const crop = cropEnabled
          ? {
              x: Number($("crop-x").value) || 0,
              y: Number($("crop-y").value) || 0,
              w: Number($("crop-w").value) || 640,
              h: Number($("crop-h").value) || 480,
            }
          : null;
        await invoke("lcd_start_monitor", {
          monitorIndex: Number($("monitor-select").value) || 0,
          width: state.lcdWidth,
          height: state.lcdHeight,
          rotate: state.rotate,
          fps: Number($("monitor-fps").value),
          crop,
        });
        setLiveBadge(true, "Mini monitor");
        setFeedback("Proyectando monitor en vivo.");
      } else if (state.lcdMode === "pet") {
        await invoke("lcd_start_pet", {
          width: state.lcdWidth,
          height: state.lcdHeight,
          rotate: state.rotate,
        });
        setLiveBadge(true, "Mascota");
        setFeedback("Mascota activa en la pantalla.");
      }
    } catch (err) {
      setFeedback(String(err), true);
    }
  } else if (state.view === "rgb") {
    const rgb = hexToRgb(state.rgbHex);
    if (!rgb) return setFeedback("Código HEX inválido (usa formato #RRGGBB).");

    const target = $("rgb-target-select").value || "all";
    const deviceIds = target === "all" ? state.rgbDevices.map((d) => d.id) : [target];
    if (deviceIds.length === 0) return setFeedback("No hay dispositivos RGB seleccionados.");

    const zone = target === "all" ? null : $("rgb-zone-select").value || null;
    const payload = {
      zone,
      effect: state.rgbMode,
      r: rgb.r,
      g: rgb.g,
      b: rgb.b,
      brightness: state.rgbBrightness,
      speed: state.rgbSpeed,
    };
    try {
      const msg = await invoke("rgb_apply", {
        deviceIds,
        params: payload,
      });
      deviceIds.forEach((id) => { state.rgbStates[id] = { ...payload }; });
      setFeedback(state.rgbMode === "off" ? `${msg} (Apagado).` : `${msg} (${state.rgbHex}).`);
    } catch (err) {
      setFeedback(String(err), true);
    }
  }
}

/* Eventos */
let sidebarAutoCloseTimer = null;
function setSidebarCollapsed(collapsed) {
  clearTimeout(sidebarAutoCloseTimer);
  state.sidebarCollapsed = Boolean(collapsed);
  $("app-shell").classList.toggle("collapsed", state.sidebarCollapsed);
  if (!state.sidebarCollapsed) {
    sidebarAutoCloseTimer = setTimeout(() => {
      setSidebarCollapsed(true);
    }, 6000);
  }
}

$("btn-toggle-sidebar").addEventListener("click", () => {
  setSidebarCollapsed(!state.sidebarCollapsed);
});

$("btn-close-settings").addEventListener("click", () => {
  switchView(state.lastMainView || "lcd");
});

document.querySelectorAll(".nav-item").forEach((btn) => {
  btn.addEventListener("click", () => {
    switchView(btn.dataset.view);
    renderDevicesStrip();
  });
});

document.querySelectorAll("#lcd-mode-grid .mode-btn").forEach((btn) => {
  btn.addEventListener("click", () => setLcdMode(btn.dataset.mode));
});

$("btn-rot-left").addEventListener("click", () => setRotation(state.rotate - 90));
$("btn-rot-right").addEventListener("click", () => setRotation(state.rotate + 90));
$("rotate-select").addEventListener("change", (e) => setRotation(Number(e.target.value)));

document.querySelectorAll("#fit-row .seg-btn").forEach((btn) => {
  btn.addEventListener("click", () => {
    state.fit = btn.dataset.fit;
    document.querySelectorAll("#fit-row .seg-btn").forEach((b) => b.classList.toggle("active", b === btn));
    updateImagePreviewTransform();
    persistUiPrefs();
  });
});

$("btn-canvas-mode").addEventListener("click", () => setCanvasMode(!state.canvasMode));

$("btn-zoom-in").addEventListener("click", () => {
  if (state.lcdMode === "pet") {
    const lay = getActivePet().layout;
    lay.scale = Math.min(1.8, +(lay.scale + 0.1).toFixed(2));
    applyPetLayout(true);
    return;
  }
  state.zoom = Math.min(3.0, +(state.zoom + 0.15).toFixed(2));
  updateImagePreviewTransform();
});
$("btn-zoom-out").addEventListener("click", () => {
  if (state.lcdMode === "pet") {
    const lay = getActivePet().layout;
    lay.scale = Math.max(0.4, +(lay.scale - 0.1).toFixed(2));
    applyPetLayout(true);
    return;
  }
  state.zoom = Math.max(1.0, +(state.zoom - 0.15).toFixed(2));
  updateImagePreviewTransform();
});
$("btn-reset-crop").addEventListener("click", () => {
  if (state.lcdMode === "pet") {
    getActivePet().layout = { offset_x: 0, offset_y: 0, scale: 1.0 };
    applyPetLayout(true);
    return;
  }
  state.zoom = 1.0;
  state.panX = 0.0;
  state.panY = 0.0;
  updateImagePreviewTransform();
});

// Edición interactiva directa sobre el lienzo en Editar (arrastre + rueda de zoom)
let dragState = null;
$("lcd-screen").addEventListener("wheel", (e) => {
  if (!state.canvasMode) return;
  e.preventDefault();
  const delta = e.deltaY < 0 ? 0.08 : -0.08;
  if (state.lcdMode === "pet") {
    const lay = getActivePet().layout;
    lay.scale = Math.max(0.4, Math.min(1.8, +(lay.scale + delta).toFixed(2)));
    applyPetLayout(true);
    return;
  }
  state.zoom = Math.max(1.0, Math.min(3.0, +(state.zoom + delta).toFixed(2)));
  updateImagePreviewTransform();
}, { passive: false });

$("lcd-preview-img").addEventListener("pointerdown", (e) => {
  if (!state.canvasMode) return;
  dragState = { mode: "img", x: e.clientX, y: e.clientY, panX: state.panX, panY: state.panY };
  e.currentTarget.setPointerCapture(e.pointerId);
});
$("lcd-preview-img").addEventListener("pointermove", (e) => {
  if (!dragState || dragState.mode !== "img") return;
  const dx = (e.clientX - dragState.x) / 100;
  const dy = (e.clientY - dragState.y) / 100;
  state.panX = Math.max(-1, Math.min(1, dragState.panX + dx));
  state.panY = Math.max(-1, Math.min(1, dragState.panY + dy));
  updateImagePreviewTransform();
});
$("lcd-preview-img").addEventListener("pointerup", () => { dragState = null; });

function bindPetDrag(el) {
  if (!el) return;
  el.addEventListener("pointerdown", (e) => {
    if (!state.canvasMode) return;
    const lay = getActivePet().layout;
    dragState = {
      mode: "pet",
      x: e.clientX,
      y: e.clientY,
      ox: lay.offset_x,
      oy: lay.offset_y,
    };
    e.currentTarget.setPointerCapture(e.pointerId);
  });
  el.addEventListener("pointermove", (e) => {
    if (!dragState || dragState.mode !== "pet") return;
    const lay = getActivePet().layout;
    const dx = (e.clientX - dragState.x) / 105;
    const dy = (e.clientY - dragState.y) / 105;
    lay.offset_x = Math.max(-1, Math.min(1, +(dragState.ox + dx).toFixed(3)));
    lay.offset_y = Math.max(-1, Math.min(1, +(dragState.oy + dy).toFixed(3)));
    applyPetLayout(true);
  });
  el.addEventListener("pointerup", () => { dragState = null; });
}
bindPetDrag($("lcd-preview-pet"));
bindPetDrag($("lcd-preview-pet-sprite"));

const rgbDrop = $("rgb-mode-dropdown");
const rgbDropMenu = $("rgb-mode-menu");
const rgbDropTrigger = $("rgb-mode-trigger");

function closeRgbModeMenu() {
  rgbDrop.classList.remove("open");
  rgbDropMenu.classList.add("hidden");
  rgbDropTrigger.setAttribute("aria-expanded", "false");
}

rgbDropTrigger.addEventListener("click", (e) => {
  e.stopPropagation();
  const willOpen = rgbDropMenu.classList.contains("hidden");
  rgbDrop.classList.toggle("open", willOpen);
  rgbDropMenu.classList.toggle("hidden", !willOpen);
  rgbDropTrigger.setAttribute("aria-expanded", String(willOpen));
});

document.addEventListener("click", (e) => {
  if (!rgbDrop.contains(e.target)) closeRgbModeMenu();
});

document.querySelectorAll("#rgb-mode-menu .custom-select-option").forEach((opt) => {
  opt.addEventListener("click", () => {
    setRgbModeUi(opt.dataset.rgbMode);
    closeRgbModeMenu();
    syncRam3D();
  });
});

document.querySelectorAll("#rgb-swatches .swatch").forEach((sw) => {
  sw.addEventListener("click", () => {
    state.rgbHex = sw.dataset.hex;
    $("rgb-hex").value = state.rgbHex;
    $("rgb-picker").value = state.rgbHex;
    document.querySelectorAll("#rgb-swatches .swatch").forEach((b) => b.classList.toggle("active", b === sw));
    syncRam3D();
  });
});

$("rgb-picker").addEventListener("input", (e) => {
  state.rgbHex = e.target.value.toUpperCase();
  $("rgb-hex").value = state.rgbHex;
  syncRam3D();
});
$("rgb-hex").addEventListener("input", (e) => {
  const val = e.target.value.toUpperCase();
  if (hexToRgb(val)) {
    state.rgbHex = val;
    $("rgb-picker").value = val;
    syncRam3D();
  }
});
$("rgb-brightness").addEventListener("input", (e) => {
  state.rgbBrightness = Number(e.target.value);
  $("rgb-brightness-val").textContent = `${state.rgbBrightness}%`;
  syncRam3D();
});
$("rgb-speed").addEventListener("input", (e) => {
  state.rgbSpeed = Number(e.target.value);
  $("rgb-speed-val").textContent = ["Baja", "Media", "Alta"][state.rgbSpeed] || "Media";
  syncRam3D();
});
$("rgb-target-select").addEventListener("change", (e) => {
  state.rgbTarget = e.target.value;
  populateZoneSelect();
  applyRgbStateToUi(state.rgbTarget);
  renderDevicesStrip();
});
$("rgb-zone-select").addEventListener("change", syncRam3D);

$("gif-speed").addEventListener("input", (e) => {
  $("gif-speed-val").textContent = `${Number(e.target.value).toFixed(2).replace(/\.00$/, ".0")}×`;
});
$("video-fps").addEventListener("input", (e) => {
  $("video-fps-val").textContent = `${e.target.value} FPS`;
});
$("monitor-fps").addEventListener("input", (e) => {
  $("monitor-fps-val").textContent = `${e.target.value} FPS`;
  updateMonitorPreviewText();
});
$("monitor-select").addEventListener("change", updateMonitorPreviewText);
$("monitor-crop-enabled").addEventListener("change", (e) => {
  $("crop-fields").classList.toggle("hidden", !e.target.checked);
});

$("btn-browse").addEventListener("click", browseFile);
$("btn-primary-action").addEventListener("click", applyPrimaryAction);
$("btn-refresh-devices").addEventListener("click", refreshStatus);
$("btn-refresh-logs").addEventListener("click", refreshStatus);
$("btn-clear-logs").addEventListener("click", () => { $("log-console").innerHTML = ""; });

$("btn-stop").addEventListener("click", async () => {
  await invoke("stop_lcd");
  setLiveBadge(false);
  setFeedback("Transmisión detenida.");
});

$("btn-test-pattern").addEventListener("click", async () => {
  try {
    await invoke("lcd_test_pattern", { width: state.lcdWidth, height: state.lcdHeight });
    setLiveBadge(true, "Patrón de prueba");
    setFeedback("Patrón de prueba enviado.");
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("chk-autostart").addEventListener("change", async (e) => {
  const wanted = e.target.checked;
  try {
    const res = await invoke("set_autostart", { enabled: wanted });
    e.target.checked = Boolean(res);
    setFeedback(res ? "Inicio automático activado." : "Inicio automático desactivado.");
  } catch (err) {
    e.target.checked = !wanted;
    setFeedback(String(err), true);
  }
});

$("btn-vdd-action").addEventListener("click", async () => {
  const btn = $("btn-vdd-action");
  btn.disabled = true;
  try {
    if (!state.vdd.installed) {
      btn.textContent = "Configurando monitor…";
      setFeedback("Configurando monitor secundario virtual…");
      await invoke("vdd_install");
      await refreshVddAndMonitors(true);
      setFeedback("Monitor secundario virtual instalado y listo.");
    } else if (state.vdd.enabled) {
      btn.textContent = "Desactivando…";
      await invoke("vdd_toggle", { enable: false });
      const lcdNavBtn = document.querySelector('.nav-item[data-view="lcd"]');
  if (lcdNavBtn) lcdNavBtn.classList.toggle("hidden", !state.lcdConnected);
  if (!state.lcdConnected && state.view === "lcd") {
    switchView("rgb");
  }

  await refreshVddAndMonitors(false);
      setFeedback("Monitor secundario virtual desactivado.");
    } else {
      btn.textContent = "Activando…";
      await invoke("vdd_toggle", { enable: true });
      await refreshVddAndMonitors(true);
      setFeedback("Monitor secundario virtual activado y seleccionado.");
    }
  } catch (err) {
    setFeedback(String(err), true);
    const lcdNavBtn = document.querySelector('.nav-item[data-view="lcd"]');
  if (lcdNavBtn) lcdNavBtn.classList.toggle("hidden", !state.lcdConnected);
  if (!state.lcdConnected && state.view === "lcd") {
    switchView("rgb");
  }

  await refreshVddAndMonitors(false);
  } finally {
    btn.disabled = false;
  }
});

/* ============================================================================
 * Mascotas (Multi-proveedor IA, sprites propios, reglas por programa y layout)
 * ========================================================================== */

const AI_PROVIDERS = {
  openrouter: { url: "https://openrouter.ai/api/v1/chat/completions", model: "google/gemini-2.0-flash-001" },
  nanogpt:    { url: "https://nano-gpt.com/api/v1/chat/completions", model: "gpt-4o-mini" },
  openai:     { url: "https://api.openai.com/v1/chat/completions", model: "gpt-4o-mini" },
  gemini:     { url: "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions", model: "gemini-2.0-flash" },
  groq:       { url: "https://api.groq.com/openai/v1/chat/completions", model: "llama-3.3-70b-versatile" },
  deepseek:   { url: "https://api.deepseek.com/chat/completions", model: "deepseek-chat" },
  xai:        { url: "https://api.x.ai/v1/chat/completions", model: "grok-2-latest" },
  custom:     { url: "", model: "" },
};

function getActivePet() {
  if (!Array.isArray(state.petConfig.pets) || state.petConfig.pets.length === 0) {
    state.petConfig.pets = [
      {
        id: "cat",
        name: "Gatito",
        personality: "un gatito tierno, curioso y dormilón",
        builtin_kind: "cat",
        custom_sprites: {},
        app_rules: [],
        layout: { offset_x: 0, offset_y: 0, scale: 1.0 },
      },
    ];
  }
  const found = state.petConfig.pets.find((p) => p.id === state.petConfig.pet_id) || state.petConfig.pets[0];
  if (!found.custom_sprites) found.custom_sprites = {};
  if (!Array.isArray(found.app_rules)) found.app_rules = [];
  if (!found.layout) found.layout = { offset_x: 0, offset_y: 0, scale: 1.0 };
  return found;
}

function createPetAvatarEl(pet) {
  const wrap = document.createElement("span");
  wrap.className = "pet-avatar";
  const imgPath = pet.avatar || (pet.custom_sprites && pet.custom_sprites.sleep) || null;
  if (imgPath) {
    const img = document.createElement("img");
    img.src = window.__TAURI__.core.convertFileSrc(imgPath);
    img.alt = pet.name || "";
    wrap.appendChild(img);
  } else if (pet.builtin_kind === "cat" || pet.id === "cat") {
    wrap.innerHTML = `<svg width="14" height="14" viewBox="0 0 16 16" fill="none"><path d="M3 6.5L2.6 2.6L6 4.6C6.6 4.4 7.3 4.3 8 4.3C8.7 4.3 9.4 4.4 10 4.6L13.4 2.6L13 6.5C13.6 7.4 14 8.5 14 9.6C14 12.2 11.3 13.8 8 13.8C4.7 13.8 2 12.2 2 9.6C2 8.5 2.4 7.4 3 6.5Z" stroke="currentColor" stroke-width="1.35" stroke-linejoin="round"/></svg>`;
  } else {
    wrap.textContent = ((pet.name || "?").trim().charAt(0) || "?").toUpperCase();
  }
  return wrap;
}

function closePetDropdown() {
  const drop = $("pet-dropdown");
  const menu = $("pet-dropdown-menu");
  const trig = $("pet-dropdown-trigger");
  if (!drop || !menu || !trig) return;
  drop.classList.remove("open");
  menu.classList.add("hidden");
  trig.setAttribute("aria-expanded", "false");
}

function resetNewPetForm() {
  $("pet-new-name").value = "";
  $("pet-new-persona").value = "";
  state.pendingNewPetSprite = null;
  state.pendingNewPetAvatar = null;
  const prev = $("pet-new-avatar-preview");
  if (prev) {
    prev.innerHTML = `<svg width="18" height="18" viewBox="0 0 16 16" fill="none"><path d="M8 3V13M3 8H13" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/></svg>`;
  }
  $("pet-new-sprite-note").textContent = "Opcional: elige foto de perfil y/o sprite inicial.";
}

function renderPetSelector() {
  const current = $("pet-dropdown-current");
  const menu = $("pet-dropdown-menu");
  if (!current || !menu) return;

  const active = getActivePet();
  current.innerHTML = "";
  current.appendChild(createPetAvatarEl(active));
  const curName = document.createElement("span");
  curName.textContent = active.name;
  current.appendChild(curName);

  menu.innerHTML = "";
  state.petConfig.pets.forEach((p) => {
    const opt = document.createElement("button");
    opt.type = "button";
    opt.className = `custom-select-option ${p.id === active.id ? "active" : ""}`;
    opt.setAttribute("role", "option");
    opt.appendChild(createPetAvatarEl(p));
    const nm = document.createElement("span");
    nm.textContent = p.name;
    opt.appendChild(nm);
    opt.addEventListener("click", async () => {
      state.petConfig.pet_id = p.id;
      closePetDropdown();
      renderPetSelector();
      try {
        await savePetConfigFromUi();
        setFeedback(`Mascota activa: ${getActivePet().name}.`);
      } catch (err) {
        setFeedback(String(err), true);
      }
    });
    menu.appendChild(opt);
  });

  $("btn-pet-delete").disabled = active.id === "cat";
  $("pet-chat-input").placeholder = `Pregúntale a ${active.name}…`;
  applyPetLayout(false);
  renderPetActions();
  syncPetSpritePreview(state.petCurrentEmotion || "sleep");
}

let lastPetSpriteSrc = "";
function syncPetSpritePreview(emotion = "sleep", explicitPath = null) {
  state.petCurrentEmotion = (emotion || "sleep").toLowerCase();
  if (state.lcdMode !== "pet") return;
  const active = getActivePet();
  const spritePath =
    explicitPath ||
    active.custom_sprites[state.petCurrentEmotion] ||
    (active.builtin_kind !== "cat" && active.id !== "cat" ? active.custom_sprites.sleep : null) ||
    null;

  const canvasEl = $("lcd-preview-pet");
  const imgEl = $("lcd-preview-pet-sprite");
  if (!canvasEl || !imgEl) return;

  if (spritePath) {
    const src = window.__TAURI__.core.convertFileSrc(spritePath);
    if (lastPetSpriteSrc !== src) {
      imgEl.src = src;
      lastPetSpriteSrc = src;
    }
    $("lcd-empty").classList.add("hidden");
    canvasEl.classList.add("hidden");
    imgEl.classList.remove("hidden");
    if (window.PetPreview) window.PetPreview.setActive(false);
    applyPetSpriteTransform();
  } else if (active.builtin_kind === "cat" || active.id === "cat") {
    $("lcd-empty").classList.add("hidden");
    imgEl.classList.add("hidden");
    canvasEl.classList.remove("hidden");
    if (window.PetPreview) {
      window.PetPreview.setEmotion(state.petCurrentEmotion);
      window.PetPreview.setActive(state.view === "lcd");
    }
  } else {
    imgEl.classList.add("hidden");
    canvasEl.classList.add("hidden");
    if (window.PetPreview) window.PetPreview.setActive(false);
    $("lcd-empty").classList.remove("hidden");
    $("lcd-empty").querySelector(".lcd-empty-hint").textContent = "Sin sprite asignado";
  }
}

function applyPetSpriteTransform() {
  const imgEl = $("lcd-preview-pet-sprite");
  if (!imgEl) return;
  const lay = getActivePet().layout;
  imgEl.style.left = `${50 + lay.offset_x * 42}%`;
  imgEl.style.top = `${50 + lay.offset_y * 42}%`;
  imgEl.style.transform = `translate(-50%, -50%) scale(${lay.scale})`;
}

let petLayoutTimer = null;
function applyPetLayout(saveToBackend = false) {
  const lay = getActivePet().layout;
  if (window.PetPreview) window.PetPreview.setLayout(lay);
  applyPetSpriteTransform();
  if (state.lcdMode === "pet") {
    $("canvas-zoom-label").textContent = `${lay.scale.toFixed(1)}×`;
  }
  if (saveToBackend) {
    clearTimeout(petLayoutTimer);
    petLayoutTimer = setTimeout(() => {
      invoke("pet_set_layout", { layout: lay }).catch(() => {});
    }, 80);
  }
}

function baseName(p) {
  if (!p) return "";
  return p.split(/[\\/]/).pop() || p;
}

function ensurePetActions(pet) {
  if (!Array.isArray(pet.actions) || pet.actions.length === 0) {
    const base = [
      ["sleep", "Dormir"],
      ["happy", "Feliz"],
      ["curious", "Curioso"],
      ["surprised", "Sorpresa"],
      ["love", "Cariño"],
      ["minecraft", "Minecraft"],
      ["gaming", "Gaming"],
      ["angry", "Gruñón"],
    ];
    pet.actions = base.map(([emo, label]) => ({
      id: emo,
      name: label,
      emotion: emo,
      sprite_path: (pet.custom_sprites && pet.custom_sprites[emo]) || null,
      app_only: false,
      app_match: "",
    }));
    if (Array.isArray(pet.app_rules)) {
      pet.app_rules.forEach((r) => {
        pet.actions.push({
          id: r.id || `rule_${Date.now()}`,
          name: r.match_text || "App",
          emotion: r.emotion || "happy",
          sprite_path: r.sprite_path || null,
          app_only: true,
          app_match: r.match_text || "",
        });
      });
    }
  }
  return pet.actions;
}

let petActionsDeleteMode = false;
let editingActionId = null;
let editingActionSprite = null;

function closeActionEditor() {
  const ed = $("pet-action-editor");
  if (ed) ed.classList.add("hidden");
  editingActionId = null;
  editingActionSprite = null;
}

function setActionDeleteMode(enabled) {
  petActionsDeleteMode = Boolean(enabled);
  const grid = $("pet-emo-grid");
  const btn = $("btn-pet-action-del-mode");
  if (grid) grid.classList.toggle("delete-mode", petActionsDeleteMode);
  if (btn) btn.classList.toggle("active-danger", petActionsDeleteMode);
}

function renderActionEditorThumb(emotion = "happy") {
  const wrap = $("pet-action-editor-thumb");
  if (!wrap) return;
  wrap.innerHTML = "";
  const active = getActivePet();
  const isBuiltinCat = active.builtin_kind === "cat" || active.id === "cat";
  if (editingActionSprite) {
    const img = document.createElement("img");
    img.src = window.__TAURI__.core.convertFileSrc(editingActionSprite);
    img.alt = "Sprite";
    wrap.appendChild(img);
  } else if (isBuiltinCat && window.PetPreview && window.PetPreview.renderThumb) {
    const img = document.createElement("img");
    img.src = window.PetPreview.renderThumb(emotion, 64);
    img.alt = emotion;
    wrap.appendChild(img);
  } else {
    wrap.textContent = "—";
  }
}

function openActionEditor(action = null) {
  closePetDropdown();
  setActionDeleteMode(false);
  const ed = $("pet-action-editor");
  if (!ed) return;
  editingActionId = action ? action.id : null;
  editingActionSprite = action ? action.sprite_path || null : null;

  $("pet-action-editor-title").textContent = action ? "Editar acción" : "Nueva acción";
  $("pet-action-name").value = action ? action.name || "" : "";
  const active = getActivePet();
  const isBuiltinCat = active.builtin_kind === "cat" || active.id === "cat";
  $("pet-action-sprite-note").textContent = editingActionSprite
    ? `Sprite: ${baseName(editingActionSprite)}`
    : isBuiltinCat
      ? "Usando animación del gatito."
      : "Asigna una imagen o GIF para activar esta acción.";
  renderActionEditorThumb(action ? action.emotion : "happy");
  const appOnly = Boolean(action && action.app_only);
  $("pet-action-app-only").checked = appOnly;
  $("pet-action-app-fields").classList.toggle("hidden", !appOnly);
  $("pet-action-app-match").value = action ? action.app_match || "" : "";

  ed.classList.remove("hidden");
  $("pet-action-name").focus();
}

function renderPetActions() {
  const grid = $("pet-emo-grid");
  if (!grid) return;
  grid.innerHTML = "";
  const active = getActivePet();
  const isBuiltinCat = active.builtin_kind === "cat" || active.id === "cat";
  const actions = ensurePetActions(active);
  grid.classList.toggle("delete-mode", petActionsDeleteMode);

  actions.forEach((act) => {
    const hasCustomSprite = Boolean(act.sprite_path && act.sprite_path.trim());
    const isEnabled = hasCustomSprite || isBuiltinCat;

    const item = document.createElement("div");
    item.className = "pet-action-item";

    const btn = document.createElement("button");
    btn.type = "button";
    btn.className = `pet-action-btn ${isEnabled ? "" : "is-empty"}`;
    btn.title = !isEnabled
      ? `${act.name} (sin imagen o GIF asignado)`
      : act.app_only && act.app_match
        ? `${act.name} (${act.app_match})`
        : act.name;

    if (hasCustomSprite) {
      const thumb = document.createElement("img");
      thumb.className = "pet-action-thumb";
      thumb.src = window.__TAURI__.core.convertFileSrc(act.sprite_path);
      thumb.alt = act.name;
      btn.appendChild(thumb);
    } else if (isBuiltinCat && window.PetPreview && window.PetPreview.renderThumb) {
      const thumb = document.createElement("img");
      thumb.className = "pet-action-thumb";
      thumb.src = window.PetPreview.renderThumb(act.emotion || "sleep", 48);
      thumb.alt = act.name;
      btn.appendChild(thumb);
    } else {
      const ph = document.createElement("span");
      ph.className = "pet-action-thumb-empty";
      btn.appendChild(ph);
    }

    const nameSpan = document.createElement("span");
    nameSpan.className = "pet-action-name";
    nameSpan.textContent = act.name;
    btn.appendChild(nameSpan);

    const editBtn = document.createElement("button");
    editBtn.type = "button";
    editBtn.className = "pet-action-edit";
    editBtn.title = "Editar acción";
    editBtn.innerHTML = `<svg width="12" height="12" viewBox="0 0 16 16" fill="none"><path d="M11.6 2.2L13.8 4.4L5.2 13H3V10.8L11.6 2.2Z" stroke="currentColor" stroke-width="1.4" stroke-linejoin="round"/></svg>`;
    editBtn.addEventListener("click", (e) => {
      e.stopPropagation();
      openActionEditor(act);
    });
    btn.appendChild(editBtn);

    btn.addEventListener("click", async () => {
      if (petActionsDeleteMode) {
        active.actions = active.actions.filter((x) => x.id !== act.id);
        renderPetActions();
        try {
          await savePetConfigFromUi();
          setFeedback(`Acción "${act.name}" eliminada.`);
        } catch (err) {
          setFeedback(String(err), true);
        }
        return;
      }
      if (!isEnabled) {
        setFeedback(`Asigna una imagen o GIF a "${act.name}" desde el ícono del lápiz.`);
        return;
      }
      try {
        const st = await invoke("pet_trigger_emotion", {
          emotion: act.emotion || "happy",
          spritePath: act.sprite_path || null,
          seconds: 6,
        });
        $("pet-status-label").textContent = act.name || st.label;
        syncPetSpritePreview(act.emotion || st.emotion, act.sprite_path || st.active_sprite || null);
      } catch (err) {
        setFeedback(String(err), true);
      }
    });

    const xBtn = document.createElement("button");
    xBtn.type = "button";
    xBtn.className = "pet-action-x";
    xBtn.title = "Eliminar acción";
    xBtn.textContent = "×";
    xBtn.addEventListener("click", async (e) => {
      e.stopPropagation();
      active.actions = active.actions.filter((x) => x.id !== act.id);
      renderPetActions();
      try {
        await savePetConfigFromUi();
        setFeedback(`Acción "${act.name}" eliminada.`);
      } catch (err) {
        setFeedback(String(err), true);
      }
    });

    item.appendChild(btn);
    item.appendChild(xBtn);
    grid.appendChild(item);
  });
}

function appendPetChat(text, isUser = false) {
  const box = $("pet-chat-box");
  if (!box) return;
  const div = document.createElement("div");
  div.className = `pet-msg ${isUser ? "pet-msg-user" : "pet-msg-bot"}`;
  div.textContent = text;
  box.appendChild(div);
  box.scrollTop = box.scrollHeight;
}

function showPetBubble(text, ms = 6000) {
  const el = $("lcd-pet-bubble");
  if (!el) return;
  const clean = String(text || "").trim();
  if (!clean) {
    el.classList.add("hidden");
    return;
  }
  const short = clean.split(/\s+/).slice(0, 7).join(" ");
  el.textContent = short;
  el.classList.remove("hidden");
  clearTimeout(showPetBubble._t);
  showPetBubble._t = setTimeout(() => {
    el.classList.add("hidden");
  }, ms);
}

let currentTtsAudio = null;
async function speakPetText(text, force = false) {
  if (!force && !state.petConfig.voice_speak) return;
  const clean = String(text || "").trim();
  if (!clean) return;

  if ((state.petConfig.tts_mode || "windows") === "api") {
    try {
      if (currentTtsAudio) {
        currentTtsAudio.pause();
        currentTtsAudio = null;
      }
      const audioUrl = await invoke("voice_tts_speak", { text: clean });
      if (!audioUrl) return;
      const src = audioUrl.startsWith("data:") ? audioUrl : `data:audio/mpeg;base64,${audioUrl}`;
      const audio = new Audio(src);
      currentTtsAudio = audio;
      await audio.play();
    } catch (err) {
      pushLog(`Error TTS API: ${String(err)}`, true);
      if ($("pet-voice-saved-note")) $("pet-voice-saved-note").textContent = "Error al reproducir voz (ver logs)";
    }
    return;
  }

  if (!("speechSynthesis" in window)) return;
  try {
    window.speechSynthesis.cancel();
    const u = new SpeechSynthesisUtterance(clean);
    const voices = window.speechSynthesis.getVoices() || [];
    const chosenName = state.petConfig.tts_voice || "";
    const picked = chosenName
      ? voices.find((v) => v.name === chosenName)
      : voices.find((v) => (v.lang || "").toLowerCase().startsWith("es"));
    if (picked) {
      u.voice = picked;
      u.lang = picked.lang || "es-ES";
    } else {
      u.lang = "es-ES";
    }
    u.rate = Number(state.petConfig.tts_rate) || 1.0;
    u.pitch = Number(state.petConfig.tts_pitch) || 1.1;
    window.speechSynthesis.speak(u);
  } catch (_) {}
}

function loadSystemVoices() {
  const sel = $("pet-tts-voice");
  if (!sel || !("speechSynthesis" in window)) return;
  const voices = window.speechSynthesis.getVoices() || [];
  const saved = state.petConfig.tts_voice || "";
  sel.innerHTML = `<option value="">Automática (Español)</option>`;
  const sorted = [...voices].sort((a, b) => {
    const ae = (a.lang || "").toLowerCase().startsWith("es") ? 0 : 1;
    const be = (b.lang || "").toLowerCase().startsWith("es") ? 0 : 1;
    return ae - be || a.name.localeCompare(b.name);
  });
  for (const v of sorted) {
    const opt = document.createElement("option");
    opt.value = v.name;
    opt.textContent = `${v.name} (${v.lang})`;
    sel.appendChild(opt);
  }
  sel.value = saved && Array.from(sel.options).some((o) => o.value === saved) ? saved : "";
}

function syncTtsModeVisibility() {
  const isWin = ($("pet-tts-mode")?.value || "windows") === "windows";
  const setD = (id, show) => { const el = $(id); if (el) el.style.display = show ? "" : "none"; };
  setD("pet-tts-voice-wrap", isWin);
  setD("pet-tts-rate-wrap", isWin);
  setD("pet-tts-pitch-wrap", isWin);
  setD("pet-tts-model-wrap", !isWin);
  setD("pet-tts-api-voice-wrap", !isWin);
}

async function syncPetState() {
  try {
    const st = await invoke("pet_state");
    const label = st.detected_game ? `${st.label} (${st.detected_game})` : st.label;
    $("pet-status-label").textContent = label;
    if (st.speaking_text) {
      showPetBubble(st.speaking_text, 3200);
    }
    syncPetSpritePreview(st.emotion, st.active_sprite || null);
  } catch (_) {}
}

async function savePetConfigFromUi() {
  state.petConfig.provider = $("pet-api-provider").value || "openrouter";
  state.petConfig.base_url = $("pet-api-baseurl").value.trim();
  state.petConfig.api_key = $("pet-api-key").value.trim();
  if ($("pet-chat-provider-only")) state.petConfig.chat_provider_only = $("pet-chat-provider-only").value.trim();
  if ($("pet-web-search")) state.petConfig.web_search = $("pet-web-search").checked;
  state.petConfig.model = $("pet-api-model").value.trim() || "google/gemini-2.0-flash-001";
  state.petConfig.detect_games = $("pet-detect-games").checked;
  state.petConfig.random_moods = $("pet-random-moods").checked;
  state.petConfig.voice_wake = $("pet-voice-wake").checked;
  state.petConfig.voice_speak = $("pet-voice-speak").checked;
  const micSel = $("pet-mic-device");
  if (micSel) state.petConfig.mic_device = micSel.value || "";
  if (!state.petConfig.ptt_key) state.petConfig.ptt_key = "F8";
  if ($("pet-stt-model")) state.petConfig.stt_model = $("pet-stt-model").value.trim();
  if ($("pet-stt-provider-only")) state.petConfig.stt_provider_only = $("pet-stt-provider-only").value.trim();
  if ($("pet-tts-mode")) state.petConfig.tts_mode = $("pet-tts-mode").value || "windows";
  if ($("pet-tts-voice")) state.petConfig.tts_voice = $("pet-tts-voice").value || "";
  if ($("pet-tts-rate")) state.petConfig.tts_rate = parseFloat($("pet-tts-rate").value) || 1.0;
  if ($("pet-tts-pitch")) state.petConfig.tts_pitch = parseFloat($("pet-tts-pitch").value) || 1.1;
  if ($("pet-tts-model")) state.petConfig.tts_model = $("pet-tts-model").value.trim();
  if ($("pet-tts-api-voice")) state.petConfig.tts_api_voice = $("pet-tts-api-voice").value.trim();
  state.petConfig.calendar = {
    enabled: $("cal-enabled").checked,
    calendar_id: $("cal-id").value.trim() || "primary",
    access_token: $("cal-access-token").value.trim(),
    refresh_token: $("cal-refresh-token").value.trim(),
    client_id: $("cal-client-id").value.trim(),
    client_secret: $("cal-client-secret").value.trim(),
    remind_minutes_before: Math.max(1, Number($("cal-remind-min").value) || 10),
  };
  await invoke("pet_save_config", { config: state.petConfig });
}

async function sendPetMessage(overrideText = null) {
  const input = $("pet-chat-input");
  const btn = $("btn-pet-send");
  const msg = (overrideText !== null ? String(overrideText) : input.value || "").trim();
  if (!msg) return;

  if (overrideText === null) input.value = "";
  appendPetChat(msg, true);
  btn.disabled = true;
  $("pet-status-label").textContent = "Pensando…";
  if (window.PetPreview) window.PetPreview.setEmotion("thinking");

  try {
    const res = await invoke("pet_ask", { message: msg });
    appendPetChat(res.reply, false);
    $("pet-status-label").textContent = res.label;
    showPetBubble(res.reply, 6000);
    speakPetText(res.reply);
    syncPetSpritePreview(res.emotion, null);
  } catch (err) {
    appendPetChat("No pude conectar ahora mismo. Revisa la configuración en Ajustes.", false);
    setFeedback(String(err), true);
    if (window.PetPreview) window.PetPreview.setEmotion("sleep");
  } finally {
    btn.disabled = false;
  }
}

$("btn-pet-send").addEventListener("click", () => sendPetMessage());
$("pet-chat-input").addEventListener("keydown", (e) => {
  if (e.key === "Enter") sendPetMessage();
});

$("btn-pet-action-add").addEventListener("click", (e) => {
  e.stopPropagation();
  const ed = $("pet-action-editor");
  if (!ed.classList.contains("hidden") && editingActionId === null) {
    closeActionEditor();
  } else {
    openActionEditor(null);
  }
});

$("btn-pet-action-del-mode").addEventListener("click", (e) => {
  e.stopPropagation();
  closeActionEditor();
  setActionDeleteMode(!petActionsDeleteMode);
});

$("pet-action-app-only").addEventListener("change", (e) => {
  $("pet-action-app-fields").classList.toggle("hidden", !e.target.checked);
});

$("btn-pet-action-pick-exe").addEventListener("click", async () => {
  try {
    const selected = await dialog.open({
      multiple: false,
      filters: [{ name: "Ejecutable de Windows (.exe)", extensions: ["exe"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    $("pet-action-app-match").value = baseName(selected);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-action-sprite").addEventListener("click", async () => {
  try {
    const selected = await dialog.open({
      multiple: false,
      filters: [{ name: "Imagen o GIF", extensions: ["gif", "png", "jpg", "jpeg", "webp"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    editingActionSprite = selected;
    $("pet-action-sprite-note").textContent = `Sprite: ${baseName(selected)}`;
    renderActionEditorThumb(state.petCurrentEmotion || "happy");
    syncPetSpritePreview(state.petCurrentEmotion || "happy", selected);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-action-sprite-clear").addEventListener("click", () => {
  editingActionSprite = null;
  const active = getActivePet();
  const isBuiltinCat = active.builtin_kind === "cat" || active.id === "cat";
  $("pet-action-sprite-note").textContent = isBuiltinCat
    ? "Usando animación del gatito."
    : "Asigna una imagen o GIF para activar esta acción.";
  renderActionEditorThumb(state.petCurrentEmotion || "happy");
});

$("btn-pet-action-cancel").addEventListener("click", () => {
  closeActionEditor();
  syncPetSpritePreview(state.petCurrentEmotion || "sleep");
});

$("btn-pet-action-save").addEventListener("click", async () => {
  const name = ($("pet-action-name").value || "").trim();
  if (!name) return setFeedback("Escribe un nombre para la acción.");
  const appOnly = $("pet-action-app-only").checked;
  const appMatch = appOnly ? ($("pet-action-app-match").value || "").trim() : "";
  if (appOnly && !appMatch) return setFeedback("Indica el nombre o .exe de la aplicación.");

  const active = getActivePet();
  const actions = ensurePetActions(active);
  if (editingActionId) {
    const target = actions.find((a) => a.id === editingActionId);
    if (target) {
      target.name = name;
      target.sprite_path = editingActionSprite || null;
      target.app_only = appOnly;
      target.app_match = appMatch;
      if (!appOnly && target.emotion && active.custom_sprites) {
        if (editingActionSprite) {
          active.custom_sprites[target.emotion] = editingActionSprite;
        } else {
          delete active.custom_sprites[target.emotion];
        }
      }
    }
  } else {
    actions.push({
      id: `act_${Date.now()}`,
      name,
      emotion: "happy",
      sprite_path: editingActionSprite || null,
      app_only: appOnly,
      app_match: appMatch,
    });
  }

  closeActionEditor();
  renderPetActions();
  try {
    await savePetConfigFromUi();
    setFeedback(`Acción "${name}" guardada.`);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("pet-detect-games").addEventListener("change", async () => {
  try {
    await savePetConfigFromUi();
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("pet-dropdown-trigger").addEventListener("click", (e) => {
  e.stopPropagation();
  const drop = $("pet-dropdown");
  const menu = $("pet-dropdown-menu");
  const willOpen = menu.classList.contains("hidden");
  drop.classList.toggle("open", willOpen);
  menu.classList.toggle("hidden", !willOpen);
  $("pet-dropdown-trigger").setAttribute("aria-expanded", String(willOpen));
});

document.addEventListener("click", (e) => {
  const drop = $("pet-dropdown");
  if (drop && !drop.contains(e.target)) closePetDropdown();

  const createBox = $("pet-create-box");
  const newToggle = $("btn-pet-new-toggle");
  if (createBox && !createBox.classList.contains("hidden")) {
    if (!createBox.contains(e.target) && (!newToggle || !newToggle.contains(e.target))) {
      createBox.classList.add("hidden");
    }
  }

  const actionEd = $("pet-action-editor");
  const actionAdd = $("btn-pet-action-add");
  if (actionEd && !actionEd.classList.contains("hidden")) {
    if (
      !actionEd.contains(e.target) &&
      (!actionAdd || !actionAdd.contains(e.target)) &&
      !e.target.closest(".pet-action-edit")
    ) {
      closeActionEditor();
    }
  }

  if (petActionsDeleteMode) {
    const delBtn = $("btn-pet-action-del-mode");
    const grid = $("pet-emo-grid");
    if ((!delBtn || !delBtn.contains(e.target)) && (!grid || !grid.contains(e.target))) {
      setActionDeleteMode(false);
    }
  }
});

$("btn-pet-new-toggle").addEventListener("click", (e) => {
  e.stopPropagation();
  closePetDropdown();
  const box = $("pet-create-box");
  box.classList.toggle("hidden");
  if (!box.classList.contains("hidden")) $("pet-new-name").focus();
});

$("btn-pet-new-avatar").addEventListener("click", async () => {
  try {
    const selected = await dialog.open({
      multiple: false,
      filters: [{ name: "Foto de perfil (Imagen / GIF)", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    state.pendingNewPetAvatar = selected;
    const prev = $("pet-new-avatar-preview");
    if (prev) {
      prev.innerHTML = "";
      const img = document.createElement("img");
      img.src = window.__TAURI__.core.convertFileSrc(selected);
      img.alt = "Avatar";
      prev.appendChild(img);
    }
    $("pet-new-sprite-note").textContent = `Foto elegida: ${baseName(selected)}`;
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-pick-avatar").addEventListener("click", async () => {
  try {
    const selected = await dialog.open({
      multiple: false,
      filters: [{ name: "Foto de perfil (Imagen / GIF)", extensions: ["png", "jpg", "jpeg", "webp", "gif"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    getActivePet().avatar = selected;
    renderPetSelector();
    await savePetConfigFromUi();
    setFeedback("Foto de perfil actualizada.");
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-clear-avatar").addEventListener("click", async () => {
  getActivePet().avatar = null;
  renderPetSelector();
  try {
    await savePetConfigFromUi();
    setFeedback("Foto de perfil restablecida.");
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-new-sprite").addEventListener("click", async () => {
  try {
    const selected = await dialog.open({
      multiple: false,
      filters: [{ name: "Sprites (GIF / Imagen)", extensions: ["gif", "png", "jpg", "jpeg", "webp"] }],
    });
    if (!selected || Array.isArray(selected)) return;
    state.pendingNewPetSprite = selected;
    $("pet-new-sprite-note").textContent = `Sprite elegido: ${baseName(selected)}`;
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-create-save").addEventListener("click", async () => {
  const name = ($("pet-new-name").value || "").trim();
  if (!name) return setFeedback("Escribe un nombre para la nueva mascota.");
  const persona = ($("pet-new-persona").value || "").trim() || `${name}, una mascota digital amigable y expresiva`;
  const id = `pet_${Date.now()}`;
  const custom_sprites = {};
  if (state.pendingNewPetSprite) {
    custom_sprites.sleep = state.pendingNewPetSprite;
  }
  state.petConfig.pets.push({
    id,
    name,
    personality: persona,
    builtin_kind: "custom",
    avatar: state.pendingNewPetAvatar || null,
    custom_sprites,
    app_rules: [],
    layout: { offset_x: 0, offset_y: 0, scale: 1.0 },
  });
  state.petConfig.pet_id = id;
  resetNewPetForm();
  $("pet-create-box").classList.add("hidden");
  renderPetSelector();
  try {
    await savePetConfigFromUi();
    setFeedback(`Mascota "${name}" creada y seleccionada.`);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-pet-delete").addEventListener("click", async () => {
  const active = getActivePet();
  if (active.id === "cat") return;
  state.petConfig.pets = state.petConfig.pets.filter((p) => p.id !== active.id);
  state.petConfig.pet_id = state.petConfig.pets[0].id;
  renderPetSelector();
  try {
    await savePetConfigFromUi();
    setFeedback(`Mascota "${active.name}" eliminada.`);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

function syncPetEndpointVisibility() {
  const wrap = $("pet-api-baseurl-wrap");
  if (!wrap) return;
  wrap.style.display = $("pet-api-provider").value === "custom" ? "" : "none";
}

$("pet-api-provider").addEventListener("change", (e) => {
  const preset = AI_PROVIDERS[e.target.value];
  if (preset) {
    if (preset.url) $("pet-api-baseurl").value = preset.url;
    if (preset.model) $("pet-api-model").value = preset.model;
  }
  syncPetEndpointVisibility();
});

$("btn-go-pet-settings").addEventListener("click", () => {
  switchView("settings");
  setTimeout(() => $("pet-api-provider").focus(), 40);
});

$("btn-save-pet-api").addEventListener("click", async () => {
  try {
    await savePetConfigFromUi();
    $("pet-api-saved-note").textContent = "Guardado.";
    setTimeout(() => { $("pet-api-saved-note").textContent = ""; }, 2500);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

["pet-api-model", "pet-api-baseurl", "pet-api-key", "pet-chat-provider-only", "pet-stt-model", "pet-stt-provider-only", "pet-tts-model", "pet-tts-api-voice"].forEach((id) => {
  $(id)?.addEventListener("change", () => {
    savePetConfigFromUi().catch(() => {});
  });
});

$("pet-web-search")?.addEventListener("change", () => savePetConfigFromUi().catch(() => {}));
$("pet-tts-mode")?.addEventListener("change", () => {
  syncTtsModeVisibility();
  savePetConfigFromUi().catch(() => {});
});
$("pet-tts-voice")?.addEventListener("change", () => savePetConfigFromUi().catch(() => {}));
$("pet-tts-rate")?.addEventListener("input", (e) => {
  if ($("pet-tts-rate-val")) $("pet-tts-rate-val").textContent = `${Number(e.target.value).toFixed(2).replace(/0$/, "")}×`;
});
$("pet-tts-rate")?.addEventListener("change", () => savePetConfigFromUi().catch(() => {}));
$("pet-tts-pitch")?.addEventListener("input", (e) => {
  if ($("pet-tts-pitch-val")) $("pet-tts-pitch-val").textContent = Number(e.target.value).toFixed(2).replace(/0$/, "");
});
$("pet-tts-pitch")?.addEventListener("change", () => savePetConfigFromUi().catch(() => {}));
$("btn-test-tts")?.addEventListener("click", () => {
  savePetConfigFromUi().catch(() => {});
  const name = getActivePet().name || "Gatito";
  speakPetText(`Hola, soy ${name}. Así suena mi voz.`, true);
});
$("btn-save-voice-cfg")?.addEventListener("click", async () => {
  try {
    await savePetConfigFromUi();
    if ($("pet-voice-saved-note")) {
      $("pet-voice-saved-note").textContent = "Guardado.";
      setTimeout(() => { $("pet-voice-saved-note").textContent = ""; }, 2500);
    }
  } catch (err) {
    setFeedback(String(err), true);
  }
});
if ("speechSynthesis" in window) {
  window.speechSynthesis.onvoiceschanged = loadSystemVoices;
}

setInterval(() => {
  if (!document.hidden && state.view === "lcd" && state.lcdMode === "pet") {
    syncPetState();
  }
}, 2000);

/* ============================================================================
 * Perfiles guardados e hidratación de lo que ya está aplicado en pantalla
 * ========================================================================== */

function hydrateSavedLcd(saved) {
  if (!saved || !saved.kind) return;
  const kind = saved.kind;
  if (typeof saved.rotate === "number") setRotation(saved.rotate, false);
  if (saved.transform && typeof saved.transform.rotate === "number") {
    setRotation(saved.transform.rotate, false);
  }

  if (kind === "image" || kind === "gif") {
    state.selectedFile = saved.path || "";
    $("file-path-input").value = state.selectedFile;
    if (saved.transform) {
      state.fit = saved.transform.fit || "cover";
      state.zoom = saved.transform.zoom || 1.0;
      state.panX = saved.transform.pan_x || 0.0;
      state.panY = saved.transform.pan_y || 0.0;
      document.querySelectorAll("#fit-row .seg-btn").forEach((b) =>
        b.classList.toggle("active", b.dataset.fit === state.fit)
      );
    }
    if (kind === "gif" && typeof saved.speed === "number") {
      $("gif-speed").value = String(saved.speed);
      $("gif-speed-val").textContent = `${Number(saved.speed).toFixed(2).replace(/\.00$/, ".0")}×`;
    }
    setLcdMode(kind);
    if (state.selectedFile) {
      const imgEl = $("lcd-preview-img");
      imgEl.onload = () => updateImagePreviewTransform();
      imgEl.src = window.__TAURI__.core.convertFileSrc(state.selectedFile);
      imgEl.classList.remove("hidden");
      $("lcd-empty").classList.add("hidden");
    }
  } else if (kind === "video") {
    state.selectedFile = saved.path || "";
    $("file-path-input").value = state.selectedFile;
    if (typeof saved.fps === "number") {
      $("video-fps").value = String(saved.fps);
      $("video-fps-val").textContent = `${saved.fps} FPS`;
    }
    if (typeof saved.loop_video === "boolean") $("video-loop").checked = saved.loop_video;
    setLcdMode("video");
    if (state.selectedFile) {
      $("lcd-empty").querySelector(".lcd-empty-hint").textContent = baseName(state.selectedFile);
    }
  } else if (kind === "monitor") {
    if (typeof saved.monitor_index === "number") $("monitor-select").value = String(saved.monitor_index);
    if (typeof saved.fps === "number") {
      $("monitor-fps").value = String(saved.fps);
      $("monitor-fps-val").textContent = `${saved.fps} FPS`;
    }
    if (saved.crop) {
      $("monitor-crop-enabled").checked = true;
      $("crop-fields").classList.remove("hidden");
      $("crop-x").value = saved.crop.x;
      $("crop-y").value = saved.crop.y;
      $("crop-w").value = saved.crop.w;
      $("crop-h").value = saved.crop.h;
    }
    setLcdMode("monitor");
  } else if (kind === "pet") {
    setLcdMode("pet");
  }
}

function renderPresets() {
  const strip = $("profiles-strip");
  if (!strip) return;
  strip.innerHTML = "";
  if (!state.presets || state.presets.length === 0) {
    const empty = document.createElement("span");
    empty.className = "helper-note";
    empty.textContent = "Aún no tienes perfiles guardados. Usa «Guardar perfil» para guardar tu pantalla y RGB actuales.";
    strip.appendChild(empty);
    return;
  }

  state.presets.forEach((p) => {
    const chip = document.createElement("div");
    chip.className = `profile-chip ${state.activePresetId === p.id ? "active" : ""}`;
    const label = document.createElement("span");
    label.textContent = p.name;
    chip.appendChild(label);

    const del = document.createElement("button");
    del.type = "button";
    del.className = "profile-chip-del";
    del.title = "Eliminar perfil";
    del.textContent = "×";
    del.addEventListener("click", async (e) => {
      e.stopPropagation();
      try {
        await invoke("preset_delete", { id: p.id });
        await loadPresets();
        setFeedback(`Perfil "${p.name}" eliminado.`);
      } catch (err) {
        setFeedback(String(err), true);
      }
    });
    chip.appendChild(del);

    chip.addEventListener("click", async () => {
      try {
        const applied = await invoke("preset_apply", { id: p.id });
        state.activePresetId = applied.id;
        renderPresets();
        if (applied.lcd) {
          hydrateSavedLcd(applied.lcd);
          const lblMap = { image: "Imagen", gif: "GIF", video: "Video", monitor: "Mini monitor", pet: "Mascota" };
          setLiveBadge(true, lblMap[applied.lcd.kind] || "En vivo");
        }
        if (applied.rgb && Object.keys(applied.rgb).length > 0) {
          state.rgbStates = { ...state.rgbStates, ...applied.rgb };
          applyRgbStateToUi(state.rgbTarget);
        }
        setFeedback(`Perfil "${applied.name}" aplicado.`);
      } catch (err) {
        setFeedback(String(err), true);
      }
    });

    strip.appendChild(chip);
  });
}

async function loadPresets() {
  try {
    const res = await invoke("presets_list");
    state.presets = Array.isArray(res.presets) ? res.presets : [];
    state.activePresetId = res.active_id || null;
    renderPresets();
  } catch (_) {}
}

$("btn-profile-add").addEventListener("click", () => {
  const box = $("profile-save-inline");
  box.classList.toggle("hidden");
  if (!box.classList.contains("hidden")) $("profile-name-input").focus();
});

async function saveCurrentPreset() {
  const input = $("profile-name-input");
  const name = (input.value || "").trim();
  if (!name) return setFeedback("Escribe un nombre para el perfil.");
  try {
    const created = await invoke("preset_save", { name });
    input.value = "";
    $("profile-save-inline").classList.add("hidden");
    await loadPresets();
    setFeedback(`Perfil "${created.name}" guardado.`);
  } catch (err) {
    setFeedback(String(err), true);
  }
}

$("btn-profile-confirm-save").addEventListener("click", saveCurrentPreset);
$("profile-name-input").addEventListener("keydown", (e) => {
  if (e.key === "Enter") saveCurrentPreset();
});

$("pet-random-moods").addEventListener("change", async () => {
  try { await savePetConfigFromUi(); } catch (err) { setFeedback(String(err), true); }
});

$("pet-voice-speak").addEventListener("change", async () => {
  try { await savePetConfigFromUi(); } catch (err) { setFeedback(String(err), true); }
});

/* Escucha pasiva por nombre de la mascota (cierra tras 3s de silencio) */
let wakeRec = null;
let wakeListeningActive = false;
let wakeSilenceTimer = null;
let wakeCapturedText = "";

function exitWakeListening(sendCaptured) {
  clearTimeout(wakeSilenceTimer);
  const query = wakeCapturedText.trim();
  wakeCapturedText = "";
  wakeListeningActive = false;
  invoke("pet_set_listening", { listening: false }).catch(() => {});
  if (sendCaptured && query.length > 0) {
    sendPetMessage(query);
  } else {
    syncPetState();
  }
}

async function loadMicDevices() {
  const sel = $("pet-mic-device");
  if (!sel) return;
  try {
    const devices = await invoke("voice_list_devices");
    const saved = state.petConfig.mic_device || "";
    sel.innerHTML = `<option value="">Micrófono predeterminado</option>`;
    for (const name of (devices || [])) {
      const opt = document.createElement("option");
      opt.value = name;
      opt.textContent = name;
      sel.appendChild(opt);
    }
    sel.value = saved && Array.from(sel.options).some((o) => o.value === saved) ? saved : "";
  } catch (_) {}
}

let voiceEventsBound = false;
function bindNativeVoiceEvents() {
  if (voiceEventsBound || !window.__TAURI__?.event?.listen) return;
  voiceEventsBound = true;
  window.__TAURI__.event.listen("voice-log", (e) => {
    const msg = (e?.payload?.message || "").trim();
    if (msg) pushLog(msg, Boolean(e?.payload?.isError));
  });
  window.__TAURI__.event.listen("voice-level", (e) => {
    const fill = $("pet-voice-meter-fill");
    if (fill) fill.style.width = `${Math.max(0, Math.min(100, Number(e?.payload?.level) || 0))}%`;
  });
  window.__TAURI__.event.listen("voice-state", (e) => {
    const listening = Boolean(e?.payload?.listening);
    const statusText = e?.payload?.status;
    const statusEl = $("pet-voice-status");
    if (statusEl && statusText) statusEl.textContent = statusText;
    if (statusText === "Inactivo") {
      const fill = $("pet-voice-meter-fill");
      if (fill) fill.style.width = "0%";
    }
    const cancelBtn = $("btn-ptt-cancel");
    if (cancelBtn) cancelBtn.style.display = listening ? "" : "none";
    const toggleBtn = $("btn-ptt-toggle");
    if (toggleBtn) toggleBtn.style.color = listening ? "#ec4899" : "";
    const recDot = $("lcd-listening-dot");
    if (recDot) recDot.classList.toggle("hidden", !listening);
    wakeListeningActive = listening;
    if (listening) {
      $("pet-status-label").textContent = "Grabando…";
    } else {
      syncPetState();
    }
  });
  window.__TAURI__.event.listen("voice-heard", (e) => {
    const txt = (e?.payload?.text || "").trim();
    const statusEl = $("pet-voice-status");
    if (statusEl && txt) {
      statusEl.textContent = `Oído: "${txt.slice(0, 26)}${txt.length > 26 ? "…" : ""}"`;
    }
  });
  window.__TAURI__.event.listen("voice-transcript", (e) => {
    const text = (e?.payload?.text || "").trim();
    if (!text) return;
    const input = $("pet-chat-input");
    if (input) input.value = text;
    setTimeout(() => {
      if (input && input.value === text) input.value = "";
      sendPetMessage(text);
    }, 280);
  });
}

function startWakeListener() {
  bindNativeVoiceEvents();
  const statusEl = $("pet-voice-status");
  if (statusEl) statusEl.textContent = "Iniciando…";
  invoke("voice_set_enabled", { enabled: true }).catch((err) => {
    setFeedback(String(err), true);
  });
}

function stopWakeListener() {
  clearTimeout(wakeSilenceTimer);
  wakeListeningActive = false;
  wakeCapturedText = "";
  const statusEl = $("pet-voice-status");
  if (statusEl) statusEl.textContent = "Inactivo";
  const fill = $("pet-voice-meter-fill");
  if (fill) fill.style.width = "0%";
  invoke("voice_set_enabled", { enabled: false }).catch(() => {});
  invoke("pet_set_listening", { listening: false }).catch(() => {});
}

$("pet-mic-device")?.addEventListener("change", async () => {
  try {
    await savePetConfigFromUi();
    if (state.petConfig.voice_wake) {
      await invoke("voice_set_enabled", { enabled: false });
      await invoke("voice_set_enabled", { enabled: true });
    }
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("btn-refresh-mics")?.addEventListener("click", () => loadMicDevices());

$("btn-ptt-toggle")?.addEventListener("click", () => {
  bindNativeVoiceEvents();
  invoke("voice_toggle_record").catch((err) => setFeedback(String(err), true));
});

$("btn-ptt-cancel")?.addEventListener("click", () => {
  invoke("voice_cancel_record").catch(() => {});
});

let bindingPttKey = false;
function formatPttKeyLabel(spec) {
  if (!spec) return "F8";
  return spec
    .split("+")
    .map((p) => {
      if (p === "VK:0XC1" || p === "INTLRO" || p === "K56") return "K56";
      if (p === "VK:0XE2" || p === "INTLBACKSLASH") return "OEM102";
      return p;
    })
    .join("+");
}

function updatePttKeyLabel() {
  const btn = $("btn-bind-ptt-key");
  if (btn) btn.textContent = `Tecla: ${formatPttKeyLabel(state.petConfig.ptt_key)}`;
}

$("btn-bind-ptt-key")?.addEventListener("click", () => {
  const btn = $("btn-bind-ptt-key");
  if (!btn || bindingPttKey) return;
  bindingPttKey = true;
  btn.textContent = "Pulsa una tecla…";
  const onKey = async (ev) => {
    if (["Control", "Alt", "Shift", "Meta"].includes(ev.key)) return;
    ev.preventDefault();
    ev.stopPropagation();
    window.removeEventListener("keydown", onKey, true);
    bindingPttKey = false;
    if (ev.key === "Escape") {
      updatePttKeyLabel();
      return;
    }
    const parts = [];
    if (ev.ctrlKey) parts.push("CTRL");
    if (ev.altKey) parts.push("ALT");
    if (ev.shiftKey) parts.push("SHIFT");
    let k = (ev.key || "").toUpperCase();
    const code = (ev.code || "").toUpperCase();
    const vk = ev.keyCode || ev.which || 0;
    if (k === " ") k = "SPACE";
    else if (code === "INTLRO" || vk === 0xC1) k = "K56";
    else if (code === "INTLBACKSLASH" || vk === 0xE2) k = "OEM102";
    else if (!k || k === "UNIDENTIFIED" || k === "DEAD" || k === "PROCESS") {
      if (vk > 0) k = `VK:0X${vk.toString(16).toUpperCase()}`;
      else if (code) k = code;
    }
    parts.push(k);
    state.petConfig.ptt_key = parts.join("+");
    updatePttKeyLabel();
    try {
      await savePetConfigFromUi();
      if (state.petConfig.voice_wake) {
        await invoke("voice_set_enabled", { enabled: false });
        await invoke("voice_set_enabled", { enabled: true });
      }
    } catch (err) {
      setFeedback(String(err), true);
    }
  };
  window.addEventListener("keydown", onKey, true);
});

$("pet-voice-wake").addEventListener("change", async (e) => {
  const on = e.target.checked;
  if (on) startWakeListener();
  else stopWakeListener();
  try { await savePetConfigFromUi(); } catch (err) { setFeedback(String(err), true); }
});

$("btn-connect-google").addEventListener("click", async () => {
  const btn = $("btn-connect-google");
  const note = $("cal-saved-note");
  const clientId = $("cal-client-id").value.trim();
  const clientSecret = $("cal-client-secret").value.trim();
  btn.disabled = true;
  note.textContent = "Abriendo navegador para iniciar sesión…";
  try {
    await invoke("calendar_connect_google", { clientId, clientSecret });
    $("cal-enabled").checked = true;
    const cfg = await invoke("pet_get_config");
    if (cfg && cfg.calendar) {
      state.petConfig.calendar = cfg.calendar;
      $("cal-access-token").value = cfg.calendar.access_token || "";
      $("cal-refresh-token").value = cfg.calendar.refresh_token || "";
    }
    note.textContent = "Conectado con Google Calendar.";
    setTimeout(() => { note.textContent = "Conectado"; }, 3500);
  } catch (err) {
    const msg = String(err || "");
    if (msg.includes("Client ID")) {
      $("cal-dev-details").open = true;
      note.textContent = "Configura tu Client ID en Configuración avanzada (ver README).";
    } else {
      note.textContent = "Algo ha salido mal, para ver más información revisa los logs.";
    }
    setFeedback(msg, true);
  } finally {
    btn.disabled = false;
  }
});

$("btn-save-calendar").addEventListener("click", async () => {
  try {
    await savePetConfigFromUi();
    $("cal-saved-note").textContent = "Guardado.";
    setTimeout(() => { $("cal-saved-note").textContent = ""; }, 2500);
  } catch (err) {
    setFeedback(String(err), true);
  }
});

$("cal-enabled").addEventListener("change", async () => {
  try { await savePetConfigFromUi(); } catch (err) { setFeedback(String(err), true); }
});

// Recordatorios automáticos de Google Calendar (cada 60s)
const notifiedCalEvents = new Set();
setInterval(async () => {
  if (!state.petConfig.calendar || !state.petConfig.calendar.enabled) return;
  try {
    const events = await invoke("calendar_list_events");
    const nowMs = Date.now();
    const remindMs = (state.petConfig.calendar.remind_minutes_before || 10) * 60 * 1000;
    for (const ev of events) {
      if (notifiedCalEvents.has(ev.id)) continue;
      const startMs = Date.parse(ev.start);
      if (isNaN(startMs)) continue;
      const diff = startMs - nowMs;
      if (diff > -60_000 && diff <= remindMs) {
        notifiedCalEvents.add(ev.id);
        const msg = `Recordatorio: ${ev.summary}`;
        appendPetChat(msg, false);
        showPetBubble(msg, 8000);
        speakPetText(msg);
        invoke("pet_trigger_emotion", { emotion: "surprised", spritePath: null, seconds: 8 }).catch(() => {});
      }
    }
  } catch (_) {}
}, 60_000);

/* Pausa animaciones en segundo plano / bandeja */
document.addEventListener("visibilitychange", () => {
  document.body.classList.toggle("is-hidden", document.hidden);
});

/* Arranque */
(async function boot() {
  if (window.RamScene3D) {
    window.RamScene3D.init($("ram-3d-container"));
  }
  if (window.PetPreview) {
    window.PetPreview.init($("lcd-preview-pet"));
  }
  try {
    const petCfg = await invoke("pet_get_config");
    state.petConfig = {
      provider: petCfg.provider || "openrouter",
      base_url: petCfg.base_url || "https://openrouter.ai/api/v1/chat/completions",
      api_key: petCfg.api_key || "",
      chat_provider_only: petCfg.chat_provider_only || "",
      web_search: Boolean(petCfg.web_search),
      model: petCfg.model || "google/gemini-2.0-flash-001",
      detect_games: petCfg.detect_games !== false,
      random_moods: petCfg.random_moods !== false,
      voice_wake: Boolean(petCfg.voice_wake),
      voice_speak: Boolean(petCfg.voice_speak),
      mic_device: petCfg.mic_device || "",
      ptt_key: petCfg.ptt_key || "F8",
      stt_model: petCfg.stt_model || "",
      stt_provider_only: petCfg.stt_provider_only || "",
      tts_mode: petCfg.tts_mode || "windows",
      tts_voice: petCfg.tts_voice || "",
      tts_rate: Number(petCfg.tts_rate) || 1.0,
      tts_pitch: Number(petCfg.tts_pitch) || 1.1,
      tts_model: petCfg.tts_model || "",
      tts_api_voice: petCfg.tts_api_voice || "",
      calendar: petCfg.calendar || {
        enabled: false,
        calendar_id: "primary",
        access_token: "",
        client_id: "",
        client_secret: "",
        refresh_token: "",
        remind_minutes_before: 10,
      },
      pet_id: petCfg.pet_id || "cat",
      pets: Array.isArray(petCfg.pets) && petCfg.pets.length > 0 ? petCfg.pets : state.petConfig.pets,
      custom_sprites: petCfg.custom_sprites || {},
      app_rules: Array.isArray(petCfg.app_rules) ? petCfg.app_rules : [],
      layout: petCfg.layout || { offset_x: 0, offset_y: 0, scale: 1.0 },
    };
    $("pet-api-provider").value = state.petConfig.provider === "ollama" ? "openrouter" : state.petConfig.provider;
    syncPetEndpointVisibility();
    $("pet-api-baseurl").value = state.petConfig.base_url;
    $("pet-api-key").value = state.petConfig.api_key;
    if ($("pet-chat-provider-only")) $("pet-chat-provider-only").value = state.petConfig.chat_provider_only || "";
    if ($("pet-web-search")) $("pet-web-search").checked = Boolean(state.petConfig.web_search);
    $("pet-api-model").value = state.petConfig.model;
    $("pet-detect-games").checked = state.petConfig.detect_games;
    $("pet-random-moods").checked = state.petConfig.random_moods;
    $("pet-voice-wake").checked = state.petConfig.voice_wake;
    $("pet-voice-speak").checked = state.petConfig.voice_speak;
    $("cal-enabled").checked = Boolean(state.petConfig.calendar.enabled);
    $("cal-id").value = state.petConfig.calendar.calendar_id || "primary";
    $("cal-remind-min").value = String(state.petConfig.calendar.remind_minutes_before || 10);
    $("cal-access-token").value = state.petConfig.calendar.access_token || "";
    $("cal-refresh-token").value = state.petConfig.calendar.refresh_token || "";
    $("cal-client-id").value = state.petConfig.calendar.client_id || "";
    $("cal-client-secret").value = state.petConfig.calendar.client_secret || "";
    try {
      const oauth = await invoke("calendar_oauth_status");
      if (oauth && oauth.connected) {
        $("cal-saved-note").textContent = "Conectado";
      }
      if (oauth && oauth.has_client) {
        $("cal-dev-details").style.display = "none";
      }
    } catch (_) {}
    bindNativeVoiceEvents();
    updatePttKeyLabel();
    if ($("pet-stt-model")) $("pet-stt-model").value = state.petConfig.stt_model || "";
    if ($("pet-stt-provider-only")) $("pet-stt-provider-only").value = state.petConfig.stt_provider_only || "";
    if ($("pet-tts-mode")) $("pet-tts-mode").value = state.petConfig.tts_mode || "windows";
    if ($("pet-tts-model")) $("pet-tts-model").value = state.petConfig.tts_model || "";
    if ($("pet-tts-api-voice")) $("pet-tts-api-voice").value = state.petConfig.tts_api_voice || "";
    if ($("pet-tts-rate")) {
      $("pet-tts-rate").value = String(state.petConfig.tts_rate || 1.0);
      if ($("pet-tts-rate-val")) $("pet-tts-rate-val").textContent = `${Number(state.petConfig.tts_rate || 1.0).toFixed(2).replace(/0$/, "")}×`;
    }
    if ($("pet-tts-pitch")) {
      $("pet-tts-pitch").value = String(state.petConfig.tts_pitch || 1.1);
      if ($("pet-tts-pitch-val")) $("pet-tts-pitch-val").textContent = Number(state.petConfig.tts_pitch || 1.1).toFixed(2).replace(/0$/, "");
    }
    syncTtsModeVisibility();
    loadSystemVoices();
    await loadMicDevices();
    if (state.petConfig.voice_wake) startWakeListener();
    renderPetSelector();
  } catch (_) {}
  try {
    const prefs = await invoke("get_ui_prefs");
    setSidebarCollapsed(true);
    state.fit = prefs.fit || "cover";
    document.querySelectorAll("#fit-row .seg-btn").forEach((b) =>
      b.classList.toggle("active", b.dataset.fit === state.fit)
    );
    setRotation(prefs.rotate || 0, false);
  } catch (_) {
    setRotation(0, false);
  }
  setLcdMode("image");
  await refreshStatus();
  try {
    const savedLcd = await invoke("get_saved_lcd");
    if (savedLcd) hydrateSavedLcd(savedLcd);
  } catch (_) {}
  await loadPresets();
})();
