// Vista previa orgánica 2D del gatito dentro del bisel LCD (se pausa automáticamente si está oculta)
window.PetPreview = (function () {
  let canvas = null;
  let ctx = null;
  let rafId = null;
  let active = false;
  let emotion = "sleep";
  let t0 = performance.now();
  const layout = { offset_x: 0, offset_y: 0, scale: 1.0 };

  const rig = {
    headY: 6,
    earPerk: 0,
    eyeOpen: 0,
    eyeHappy: 0,
    blush: 0.2,
    zzz: 1,
    mc: 0,
    gaming: 0,
    heart: 0,
    think: 0,
  };

  function lerp(a, b, k) {
    return a + (b - a) * k;
  }

  function init(el) {
    canvas = el;
    if (!canvas) return;
    ctx = canvas.getContext("2d");
    document.addEventListener("visibilitychange", syncLoop);
  }

  function setActive(on) {
    active = !!on;
    syncLoop();
  }

  function setEmotion(emo) {
    emotion = (emo || "sleep").toLowerCase();
  }

  function setLayout(next) {
    if (!next) return;
    if (typeof next.offset_x === "number") layout.offset_x = Math.max(-1, Math.min(1, next.offset_x));
    if (typeof next.offset_y === "number") layout.offset_y = Math.max(-1, Math.min(1, next.offset_y));
    if (typeof next.scale === "number") layout.scale = Math.max(0.4, Math.min(1.8, next.scale));
  }

  function syncLoop() {
    const shouldRun = active && !document.hidden && canvas && ctx;
    if (shouldRun && rafId === null) {
      rafId = requestAnimationFrame(draw);
    } else if (!shouldRun && rafId !== null) {
      cancelAnimationFrame(rafId);
      rafId = null;
    }
  }

  function drawMcBlock(cx, cy, s, diamond, alpha) {
    if (alpha < 0.03) return;
    ctx.save();
    ctx.globalAlpha = alpha;
    const x = cx - s / 2;
    const y = cy - s / 2;
    if (diamond) {
      ctx.fillStyle = "#6e7680";
      ctx.fillRect(x, y, s, s);
      ctx.fillStyle = "#28ebf5";
      const p = s / 5;
      ctx.fillRect(x + p, y + p, p, p);
      ctx.fillRect(x + s - p * 2, y + p * 2, p, p);
      ctx.fillRect(x + p * 2, y + s - p * 2, p, p);
    } else {
      ctx.fillStyle = "#7e5636";
      ctx.fillRect(x, y, s, s);
      ctx.fillStyle = "#4ab848";
      ctx.fillRect(x, y, s, s * 0.34);
      ctx.fillStyle = "#70e060";
      ctx.fillRect(x, y, s, 3);
    }
    ctx.strokeStyle = "#14191e";
    ctx.lineWidth = 1.5;
    ctx.strokeRect(x, y, s, s);
    ctx.restore();
  }

  function draw(now) {
    if (!active || document.hidden || !canvas || !ctx) {
      rafId = null;
      return;
    }
    rafId = requestAnimationFrame(draw);

    const t = (now - t0) * 0.001;
    const k = 0.1;

    const target = {
      headY: emotion === "sleep" ? 6 + Math.sin(t * 1.6) * 3 : -3 + Math.sin(t * 4) * 3.5,
      earPerk: emotion === "sleep" ? 0 : emotion === "sad" ? -0.4 : 1,
      eyeOpen: emotion === "sleep" || emotion === "happy" || emotion === "love" ? 0 : emotion === "surprised" ? 1.2 : 1,
      eyeHappy: emotion === "happy" || emotion === "love" ? 1 : 0,
      blush: emotion === "love" || emotion === "happy" ? 0.9 : 0.25,
      zzz: emotion === "sleep" ? 1 : 0,
      mc: emotion === "minecraft" ? 1 : 0,
      gaming: emotion === "gaming" ? 1 : 0,
      heart: emotion === "love" ? 1 : 0,
      think: emotion === "thinking" ? 1 : 0,
    };

    Object.keys(rig).forEach((key) => {
      rig[key] = lerp(rig[key], target[key], k);
    });

    const parent = canvas.parentElement;
    const targetW = Math.max(120, Math.round((parent ? parent.clientWidth : canvas.clientWidth) || 280));
    const targetH = Math.max(120, Math.round((parent ? parent.clientHeight : canvas.clientHeight) || 210));
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    const w = canvas.width;
    const h = canvas.height;
    ctx.clearRect(0, 0, w, h);
    ctx.fillStyle = "#07090f";
    ctx.fillRect(0, 0, w, h);

    const sc = (Math.min(w, h) / 240) * layout.scale;
    const cx = w * (0.5 + layout.offset_x * 0.42);
    const cy = h * (0.54 + layout.offset_y * 0.42) + rig.headY * sc;

    // Halo de fondo
    const g = ctx.createRadialGradient(cx, cy, 8, cx, cy, 95 * sc);
    const glowColor =
      emotion === "minecraft" ? "rgba(45,215,110,0.26)" :
      emotion === "love" ? "rgba(255,60,145,0.28)" :
      emotion === "sleep" ? "rgba(75,95,195,0.22)" : "rgba(0,229,255,0.24)";
    g.addColorStop(0, glowColor);
    g.addColorStop(1, "rgba(7,9,15,0)");
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);

    // Audífonos Gaming
    if (rig.gaming > 0.04) {
      ctx.save();
      ctx.globalAlpha = rig.gaming;
      ctx.strokeStyle = "#242c3e";
      ctx.lineWidth = 7 * sc;
      ctx.beginPath();
      ctx.arc(cx, cy - 2 * sc, 66 * sc, Math.PI * 1.08, Math.PI * 1.92);
      ctx.stroke();
      ctx.fillStyle = "#1a202e";
      ctx.beginPath();
      ctx.ellipse(cx - 66 * sc, cy + 4 * sc, 11 * sc, 21 * sc, 0, 0, Math.PI * 2);
      ctx.ellipse(cx + 66 * sc, cy + 4 * sc, 11 * sc, 21 * sc, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = "#00e5ff";
      ctx.beginPath();
      ctx.ellipse(cx - 69 * sc, cy + 4 * sc, 4 * sc, 12 * sc, 0, 0, Math.PI * 2);
      ctx.ellipse(cx + 69 * sc, cy + 4 * sc, 4 * sc, 12 * sc, 0, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
    }

    // Orejas
    const earTipY = cy - (76 + rig.earPerk * 10) * sc;
    const earSpread = (48 - rig.earPerk * 4) * sc;
    [[-1, 1], [1, -1]].forEach(([dir]) => {
      ctx.fillStyle = "#22293a";
      ctx.beginPath();
      ctx.moveTo(cx + dir * 54 * sc, cy - 24 * sc);
      ctx.lineTo(cx + dir * earSpread, earTipY);
      ctx.lineTo(cx + dir * 14 * sc, cy - 46 * sc);
      ctx.closePath();
      ctx.fill();

      ctx.fillStyle = "rgba(242,140,178,0.78)";
      ctx.beginPath();
      ctx.moveTo(cx + dir * 45 * sc, cy - 30 * sc);
      ctx.lineTo(cx + dir * (earSpread - 4 * sc), earTipY + 12 * sc);
      ctx.lineTo(cx + dir * 22 * sc, cy - 44 * sc);
      ctx.closePath();
      ctx.fill();
    });

    // Cabeza
    ctx.fillStyle = "#22293a";
    ctx.strokeStyle = "#36415c";
    ctx.lineWidth = 2.5 * sc;
    ctx.beginPath();
    ctx.ellipse(cx, cy + 2 * sc, 62 * sc, 52 * sc, 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.stroke();

    // Rubor
    ctx.fillStyle = `rgba(255,110,165,${rig.blush * 0.45})`;
    ctx.beginPath();
    ctx.ellipse(cx - 34 * sc, cy + 14 * sc, 10 * sc, 5.5 * sc, 0, 0, Math.PI * 2);
    ctx.ellipse(cx + 34 * sc, cy + 14 * sc, 10 * sc, 5.5 * sc, 0, 0, Math.PI * 2);
    ctx.fill();

    // Ojos
    const eyeY = cy - 4 * sc;
    const eyeLX = cx - 22 * sc;
    const eyeRX = cx + 22 * sc;
    if (rig.eyeHappy > 0.55) {
      ctx.strokeStyle = "#ebf6ff";
      ctx.lineWidth = 3.8 * sc;
      ctx.lineCap = "round";
      [eyeLX, eyeRX].forEach((ex) => {
        ctx.beginPath();
        ctx.arc(ex, eyeY + 5 * sc, 10 * sc, Math.PI * 1.15, Math.PI * 1.85);
        ctx.stroke();
      });
    } else if (rig.eyeOpen < 0.25) {
      ctx.strokeStyle = "#afc3e1";
      ctx.lineWidth = 3.5 * sc;
      ctx.lineCap = "round";
      [eyeLX, eyeRX].forEach((ex) => {
        ctx.beginPath();
        ctx.arc(ex, eyeY - 2 * sc, 10 * sc, Math.PI * 0.15, Math.PI * 0.85);
        ctx.stroke();
      });
    } else {
      const blink = t % 4.2 > 4.05 ? 0.18 : 1;
      const iris = rig.mc > 0.5 ? "#5ff591" : "#00e5ff";
      [eyeLX, eyeRX].forEach((ex) => {
        ctx.fillStyle = iris;
        ctx.beginPath();
        ctx.ellipse(ex, eyeY, 11.5 * sc, 12.5 * rig.eyeOpen * blink * sc, 0, 0, Math.PI * 2);
        ctx.fill();
        ctx.fillStyle = "#0c101a";
        ctx.beginPath();
        ctx.ellipse(ex, eyeY, 6.2 * sc, 7.5 * rig.eyeOpen * blink * sc, 0, 0, Math.PI * 2);
        ctx.fill();
        if (blink > 0.5) {
          ctx.fillStyle = "#ffffff";
          ctx.beginPath();
          ctx.arc(ex - 3 * sc, eyeY - 3.5 * sc, 3 * sc, 0, Math.PI * 2);
          ctx.fill();
        }
      });
    }

    // Nariz y boca w
    const noseY = cy + 9 * sc;
    ctx.fillStyle = "#ff8ab2";
    ctx.beginPath();
    ctx.moveTo(cx - 4 * sc, noseY - 2 * sc);
    ctx.lineTo(cx + 4 * sc, noseY - 2 * sc);
    ctx.lineTo(cx, noseY + 3 * sc);
    ctx.closePath();
    ctx.fill();

    ctx.strokeStyle = "#d7e2f2";
    ctx.lineWidth = 2.2 * sc;
    ctx.lineCap = "round";
    ctx.beginPath();
    ctx.arc(cx - 5 * sc, noseY + 6 * sc, 5 * sc, 0.15, Math.PI * 0.9);
    ctx.stroke();
    ctx.beginPath();
    ctx.arc(cx + 5 * sc, noseY + 6 * sc, 5 * sc, 0.1, Math.PI * 0.85);
    ctx.stroke();

    // Zzz flotando
    if (rig.zzz > 0.05) {
      ctx.save();
      ctx.font = `700 ${Math.round(13 * sc)}px 'Segoe UI', sans-serif`;
      for (let i = 0; i < 3; i++) {
        const p = (t * 0.45 + i * 0.33) % 1;
        ctx.globalAlpha = (1 - Math.abs(p - 0.5) * 2) * rig.zzz;
        ctx.fillStyle = "#9bc3ff";
        ctx.fillText("z", cx + (44 + p * 20) * sc, cy - (26 + p * 44) * sc);
      }
      ctx.restore();
    }

    // Bloques Minecraft
    if (rig.mc > 0.05) {
      drawMcBlock(cx - 52 * sc, cy + 34 * sc + Math.sin(t * 3.4) * 5 * sc, 24 * sc, false, rig.mc);
      drawMcBlock(cx + 52 * sc, cy + 30 * sc + Math.sin(t * 3.4 + 1.5) * 5 * sc, 21 * sc, true, rig.mc);
    }

    // Pensando
    if (rig.think > 0.05) {
      ctx.save();
      ctx.globalAlpha = rig.think;
      ctx.fillStyle = "#00e5ff";
      for (let i = 0; i < 3; i++) {
        const b = Math.max(0, Math.sin(t * 5.5 - i * 0.7)) * 5 * sc;
        ctx.beginPath();
        ctx.arc(cx + (34 + i * 11) * sc, cy - 52 * sc - b, 3.5 * sc, 0, Math.PI * 2);
        ctx.fill();
      }
      ctx.restore();
    }
  }

  const thumbCache = {};
  function renderThumb(emo, size = 48) {
    const key = `${emo || "sleep"}_${size}`;
    if (thumbCache[key]) return thumbCache[key];
    const c = document.createElement("canvas");
    c.width = size;
    c.height = size;
    const g = c.getContext("2d");
    const e = (emo || "sleep").toLowerCase();
    const cx = size * 0.5;
    const cy = size * 0.54;
    const sc = size / 185;

    g.fillStyle = "#07090f";
    g.fillRect(0, 0, size, size);

    // Glow
    const gr = g.createRadialGradient(cx, cy, 2, cx, cy, size * 0.48);
    gr.addColorStop(0, e === "minecraft" ? "rgba(45,215,110,0.34)" : e === "love" ? "rgba(255,60,145,0.34)" : e === "sleep" ? "rgba(95,120,220,0.28)" : "rgba(0,229,255,0.30)");
    gr.addColorStop(1, "rgba(7,9,15,0)");
    g.fillStyle = gr;
    g.fillRect(0, 0, size, size);

    // Ears
    const earPerk = e === "sleep" ? 0 : e === "sad" || e === "angry" ? -0.35 : 1;
    const tipY = cy - (74 + earPerk * 8) * sc;
    [[-1], [1]].forEach(([dir]) => {
      g.fillStyle = "#22293a";
      g.beginPath();
      g.moveTo(cx + dir * 52 * sc, cy - 22 * sc);
      g.lineTo(cx + dir * 44 * sc, tipY);
      g.lineTo(cx + dir * 12 * sc, cy - 44 * sc);
      g.closePath();
      g.fill();
      g.fillStyle = "rgba(242,140,178,0.8)";
      g.beginPath();
      g.moveTo(cx + dir * 43 * sc, cy - 28 * sc);
      g.lineTo(cx + dir * 40 * sc, tipY + 12 * sc);
      g.lineTo(cx + dir * 20 * sc, cy - 42 * sc);
      g.closePath();
      g.fill();
    });

    // Head
    g.fillStyle = "#22293a";
    g.strokeStyle = "#3c4966";
    g.lineWidth = Math.max(1.2, 2.5 * sc);
    g.beginPath();
    g.ellipse(cx, cy + 2 * sc, 58 * sc, 48 * sc, 0, 0, Math.PI * 2);
    g.fill();
    g.stroke();

    // Eyes
    const ey = cy - 4 * sc;
    const el = cx - 20 * sc;
    const er = cx + 20 * sc;
    if (e === "happy" || e === "love") {
      g.strokeStyle = "#ebf6ff";
      g.lineWidth = Math.max(1.5, 4 * sc);
      g.lineCap = "round";
      [el, er].forEach((x) => {
        g.beginPath();
        g.arc(x, ey + 5 * sc, 10 * sc, Math.PI * 1.15, Math.PI * 1.85);
        g.stroke();
      });
    } else if (e === "sleep") {
      g.strokeStyle = "#afc3e1";
      g.lineWidth = Math.max(1.5, 3.6 * sc);
      g.lineCap = "round";
      [el, er].forEach((x) => {
        g.beginPath();
        g.arc(x, ey - 2 * sc, 10 * sc, Math.PI * 0.15, Math.PI * 0.85);
        g.stroke();
      });
    } else {
      g.fillStyle = e === "minecraft" ? "#5ff591" : e === "angry" ? "#fb7185" : "#00e5ff";
      [el, er].forEach((x) => {
        g.beginPath();
        g.ellipse(x, ey, 10 * sc, 11 * sc, 0, 0, Math.PI * 2);
        g.fill();
        g.fillStyle = "#0c101a";
        g.beginPath();
        g.ellipse(x, ey, 5.5 * sc, 6.5 * sc, 0, 0, Math.PI * 2);
        g.fill();
        g.fillStyle = e === "minecraft" ? "#5ff591" : e === "angry" ? "#fb7185" : "#00e5ff";
      });
    }

    // Nose
    g.fillStyle = "#ff8ab2";
    g.beginPath();
    g.moveTo(cx - 4 * sc, cy + 8 * sc);
    g.lineTo(cx + 4 * sc, cy + 8 * sc);
    g.lineTo(cx, cy + 13 * sc);
    g.closePath();
    g.fill();

    const url = c.toDataURL("image/png");
    thumbCache[key] = url;
    return url;
  }

  return { init, setActive, setEmotion, setLayout, renderThumb };
})();
