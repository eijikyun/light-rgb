// Visor de hardware estilo SignalRGB con renders de estudio reales + mapeo LED en tiempo real
window.RamScene3D = (function () {
  let containerEl = null;
  let canvas = null;
  let ctx = null;
  let rafId = null;
  let viewActive = false;
  let zoom = 1.0;
  let targetZoom = 1.0;

  const ramImg = new Image();
  let ramImgReady = false;
  ramImg.onload = () => { ramImgReady = true; };
  ramImg.src = "assets/hw-ram-fury-ddr5.png";

  const fanImg = new Image();
  let fanImgReady = false;
  fanImg.onload = () => { fanImgReady = true; };
  fanImg.src = "assets/hw-fan-120-argb.png";

  const params = {
    kind: "ram", // "ram" | "fans"
    count: 2,
    activeIndex: -1, // -1 = todos
    hex: "#00E5FF",
    brightness: 80,
    mode: "static", // "static" | "breathing" | "rainbow" | "off"
    speed: 1,
  };

  function hexToRgbObj(hex) {
    const clean = (hex || "#00E5FF").replace("#", "");
    return {
      r: parseInt(clean.slice(0, 2), 16) || 0,
      g: parseInt(clean.slice(2, 4), 16) || 229,
      b: parseInt(clean.slice(4, 6), 16) || 255,
    };
  }

  function hslToRgb(h, s, l) {
    h = ((h % 1) + 1) % 1;
    const q = l < 0.5 ? l * (1 + s) : l + s - l * s;
    const p = 2 * l - q;
    const hue2rgb = (t) => {
      if (t < 0) t += 1;
      if (t > 1) t -= 1;
      if (t < 1 / 6) return p + (q - p) * 6 * t;
      if (t < 1 / 2) return q;
      if (t < 2 / 3) return p + (q - p) * (2 / 3 - t) * 6;
      return p;
    };
    return {
      r: Math.round(hue2rgb(h + 1 / 3) * 255),
      g: Math.round(hue2rgb(h) * 255),
      b: Math.round(hue2rgb(h - 1 / 3) * 255),
    };
  }

  function sampleLedColor(t, speedMul, phaseOffset, enabled) {
    if (!enabled || params.mode === "off") {
      return { r: 40, g: 46, b: 58, intensity: 0 };
    }
    const br = Math.max(0.08, params.brightness / 100);
    if (params.mode === "rainbow") {
      const c = hslToRgb(t * 0.2 * speedMul + phaseOffset, 0.94, 0.54);
      return { r: c.r, g: c.g, b: c.b, intensity: br };
    }
    const base = hexToRgbObj(params.hex);
    if (params.mode === "breathing") {
      const pulse = 0.2 + 0.8 * (0.5 + 0.5 * Math.sin(t * 2.2 * speedMul));
      return { r: base.r, g: base.g, b: base.b, intensity: br * pulse };
    }
    return { r: base.r, g: base.g, b: base.b, intensity: br };
  }

  function drawRealRamStick(x, y, w, h, idx, isSelected, t, speedMul) {
    ctx.save();
    ctx.translate(x, y);
    if (!isSelected) ctx.globalAlpha = 0.42;

    const ledCount = 12;
    const segW = (w * 0.96) / ledCount;
    const barH = h * 0.142;

    // 1. Resplandor ambiental exterior suave y circular (sin cortes rectangulares)
    const glowR = w * 0.24;
    for (let i = 0; i < ledCount; i++) {
      const c = sampleLedColor(t, speedMul, i * 0.065 + idx * 0.18, isSelected);
      if (c.intensity > 0.02) {
        const lx = w * 0.04 + i * segW + segW * 0.5;
        const ly = barH * 0.5;
        const glow = ctx.createRadialGradient(lx, ly, 1, lx, ly, glowR);
        glow.addColorStop(0, `rgba(${c.r},${c.g},${c.b},${0.22 * c.intensity})`);
        glow.addColorStop(0.45, `rgba(${c.r},${c.g},${c.b},${0.08 * c.intensity})`);
        glow.addColorStop(1, `rgba(${c.r},${c.g},${c.b},0)`);
        ctx.fillStyle = glow;
        ctx.beginPath();
        ctx.arc(lx, ly, glowR, 0, Math.PI * 2);
        ctx.fill();
      }
    }

    // 2. Render fotorealista de la RAM DDR5 (fondo transparente)
    if (ramImgReady) {
      ctx.drawImage(ramImg, 0, 0, w, h);
    }

    // 3. Mapeo continuo y orgánico de las 12 zonas LED sobre la barra difusora blanca superior
    ctx.save();
    ctx.beginPath();
    ctx.moveTo(w * 0.005, barH);
    ctx.lineTo(w * 0.015, h * 0.06);
    ctx.lineTo(w * 0.145, 0);
    ctx.lineTo(w * 0.855, 0);
    ctx.lineTo(w * 0.985, h * 0.06);
    ctx.lineTo(w * 0.995, barH);
    ctx.closePath();
    ctx.clip();

    const activeSample = sampleLedColor(t, speedMul, idx * 0.18, isSelected);
    if (activeSample.intensity <= 0.01) {
      ctx.fillStyle = "rgba(14, 18, 26, 0.62)";
      ctx.fillRect(0, 0, w, barH + 2);
    } else {
      const stripMul = ctx.createLinearGradient(0, 0, w, 0);
      const stripScr = ctx.createLinearGradient(0, 0, w, 0);
      for (let i = 0; i < ledCount; i++) {
        const stop = i / (ledCount - 1);
        const c = sampleLedColor(t, speedMul, i * 0.065 + idx * 0.18, isSelected);
        stripMul.addColorStop(stop, `rgba(${c.r},${c.g},${c.b},${Math.min(1, 0.9 * c.intensity + 0.1)})`);
        stripScr.addColorStop(stop, `rgba(${c.r},${c.g},${c.b},${0.38 * c.intensity})`);
      }
      ctx.globalCompositeOperation = "multiply";
      ctx.fillStyle = stripMul;
      ctx.fillRect(0, 0, w, barH + 2);
      ctx.globalCompositeOperation = "screen";
      ctx.fillStyle = stripScr;
      ctx.fillRect(0, 0, w, barH + 2);
    }
    ctx.restore();

    // Etiqueta discreta del módulo
    ctx.fillStyle = isSelected ? "rgba(238,242,248,0.8)" : "rgba(147,160,184,0.45)";
    ctx.font = `600 11px "Segoe UI", sans-serif`;
    ctx.textAlign = "right";
    ctx.fillText(`RAM ${idx + 1}`, w - 8, h + 14);

    ctx.restore();
  }

  function drawRealArgbFan(cx, cy, size, idx, t, speedMul) {
    ctx.save();
    ctx.translate(cx, cy);

    const half = size * 0.5;
    const cMain = sampleLedColor(t, speedMul, idx * 0.25, true);

    // 1. Halo exterior ARGB
    if (cMain.intensity > 0.02) {
      const glow = ctx.createRadialGradient(0, 0, size * 0.22, 0, 0, size * 0.72);
      glow.addColorStop(0, `rgba(${cMain.r},${cMain.g},${cMain.b},${0.26 * cMain.intensity})`);
      glow.addColorStop(1, `rgba(${cMain.r},${cMain.g},${cMain.b},0)`);
      ctx.fillStyle = glow;
      ctx.beginPath();
      ctx.arc(0, 0, size * 0.72, 0, Math.PI * 2);
      ctx.fill();
    }

    // 2. Render fotorealista del ventilador 120mm
    if (fanImgReady) {
      ctx.drawImage(fanImg, -half, -half, size, size);
    }

    // 3. Mapeo exacto de las 16 zonas ARGB sobre el aro difusor circular
    const ringR = size * 0.448;
    const ringW = size * 0.052;
    const segs = 16;
    const step = (Math.PI * 2) / segs;

    if (cMain.intensity <= 0.01) {
      ctx.strokeStyle = "rgba(14, 18, 26, 0.55)";
      ctx.lineWidth = ringW;
      ctx.beginPath();
      ctx.arc(0, 0, ringR, 0, Math.PI * 2);
      ctx.stroke();
    } else {
      ctx.save();
      ctx.globalCompositeOperation = "multiply";
      for (let s = 0; s < segs; s++) {
        const c = sampleLedColor(t, speedMul, s / segs + idx * 0.2, true);
        ctx.strokeStyle = `rgba(${c.r},${c.g},${c.b},${Math.min(1, 0.9 * c.intensity + 0.1)})`;
        ctx.lineWidth = ringW;
        ctx.beginPath();
        ctx.arc(0, 0, ringR, s * step, (s + 1) * step + 0.05);
        ctx.stroke();
      }
      ctx.globalCompositeOperation = "screen";
      for (let s = 0; s < segs; s++) {
        const c = sampleLedColor(t, speedMul, s / segs + idx * 0.2, true);
        ctx.strokeStyle = `rgba(${c.r},${c.g},${c.b},${0.48 * c.intensity})`;
        ctx.lineWidth = ringW * 1.15;
        ctx.beginPath();
        ctx.arc(0, 0, ringR, s * step, (s + 1) * step + 0.05);
        ctx.stroke();
      }
      // Reflejo sutil sobre las aspas translúcidas
      const bladeWash = ctx.createRadialGradient(0, 0, size * 0.14, 0, 0, size * 0.42);
      bladeWash.addColorStop(0, `rgba(${cMain.r},${cMain.g},${cMain.b},${0.24 * cMain.intensity})`);
      bladeWash.addColorStop(1, `rgba(${cMain.r},${cMain.g},${cMain.b},0)`);
      ctx.fillStyle = bladeWash;
      ctx.beginPath();
      ctx.arc(0, 0, size * 0.42, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    ctx.restore();
  }

  function init(container) {
    if (!container) return;
    containerEl = container;
    container.innerHTML = "";
    canvas = document.createElement("canvas");
    canvas.style.width = "100%";
    canvas.style.height = "100%";
    canvas.style.display = "block";
    container.appendChild(canvas);
    ctx = canvas.getContext("2d");

    canvas.addEventListener(
      "wheel",
      (e) => {
        e.preventDefault();
        const delta = e.deltaY < 0 ? 0.1 : -0.1;
        targetZoom = Math.max(0.65, Math.min(1.5, +(targetZoom + delta).toFixed(2)));
      },
      { passive: false }
    );

    const ro = new ResizeObserver(() => resize());
    ro.observe(container);
    resize();

    document.addEventListener("visibilitychange", syncLoopState);
    syncLoopState();
  }

  function resize() {
    if (!canvas || !containerEl) return;
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const w = containerEl.clientWidth || 480;
    const h = containerEl.clientHeight || 300;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(h * dpr);
    if (ctx) ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  function setActive(active) {
    viewActive = !!active;
    syncLoopState();
  }

  function syncLoopState() {
    const shouldRun = viewActive && !document.hidden;
    if (shouldRun && rafId === null) {
      rafId = requestAnimationFrame(animate);
    } else if (!shouldRun && rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function update(opts) {
    Object.assign(params, opts);
  }

  function animate(now = 0) {
    if (!viewActive || document.hidden) {
      rafId = null;
      return;
    }
    rafId = requestAnimationFrame(animate);
    if (!canvas || !ctx || !containerEl) return;

    const w = containerEl.clientWidth || 480;
    const h = containerEl.clientHeight || 300;
    ctx.clearRect(0, 0, w, h);

    zoom += (targetZoom - zoom) * 0.14;
    const t = now * 0.001;
    const speedMul = params.speed === 0 ? 0.6 : params.speed === 2 ? 2.0 : 1.15;

    ctx.save();
    ctx.translate(w * 0.5, h * 0.5);
    ctx.scale(zoom, zoom);
    ctx.translate(-w * 0.5, -h * 0.5);

    if (params.kind === "fans") {
      const fanSize = Math.min(w * 0.42, h * 0.72, 220);
      const gap = fanSize * 1.12;
      drawRealArgbFan(w * 0.5 - gap * 0.5, h * 0.49, fanSize, 0, t, speedMul);
      drawRealArgbFan(w * 0.5 + gap * 0.5, h * 0.49, fanSize, 1, t, speedMul);
    } else {
      const count = Math.max(1, params.count);
      const aspect = 920 / 278;
      const maxStickW = Math.min(w * 0.78, 420);
      const maxStickH = Math.min((h * 0.72) / count, maxStickW / aspect);
      const stickH = Math.min(maxStickH, 124);
      const stickW = stickH * aspect;
      const gap = Math.max(24, stickH * 0.26);
      const totalH = count * stickH + (count - 1) * gap;
      const startY = (h - totalH) * 0.5 - 6;
      const startX = (w - stickW) * 0.5;

      for (let i = 0; i < count; i++) {
        const isSelected = params.activeIndex === -1 || params.activeIndex === i;
        drawRealRamStick(startX, startY + i * (stickH + gap), stickW, stickH, i, isSelected, t, speedMul);
      }
    }

    ctx.restore();
  }

  return { init, update, resize, setActive };
})();
