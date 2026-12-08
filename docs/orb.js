// 思考球：一条环绕球面的点阵系带（莫比乌斯缎带）。
// 只画缎带，不画球壳、不撒星点；系带宽度约一个球面的四分之一。
// 旋转相位逐帧积分：切换状态时只改变角速度、不跳相位；
// 过渡中叠一次加速旋转与轻微鼓胀，动画连续无卡顿。
(function () {
  "use strict";

  // ---------- core ----------
  function smooth01(x) {
    x = Math.min(1, Math.max(0, x));
    return x * x * (3 - 2 * x);
  }
  function makeProj(yaw, tilt, cx, cy, scale) {
    var st = Math.sin(tilt), ct = Math.cos(tilt);
    var sy = Math.sin(yaw), cyw = Math.cos(yaw);
    return function (x, y, z) {
      var x1 = x * cyw + z * sy;
      var z1 = -x * sy + z * cyw;
      var y1 = y * ct - z1 * st;
      var z2 = y * st + z1 * ct;
      return [cx + x1 * scale, cy - y1 * scale, z2];
    };
  }
  function paint(ctx, dots) {
    for (var i = 0; i < dots.length; i++) {
      var d = dots[i];
      var alpha = d.a == null ? 1 : d.a;
      var w = Math.min(1, Math.max(0, d.white));
      var g = Math.round((1 - w) * 255);
      ctx.fillStyle = "rgba(" + g + "," + g + "," + g + "," + alpha + ")";
      ctx.beginPath();
      ctx.arc(d.x, d.y, d.r, 0, Math.PI * 2);
      ctx.fill();
    }
  }
  function finalize(dots, rMin) {
    var out = [];
    for (var i = 0; i < dots.length; i++) {
      var d = dots[i];
      if ((d.a == null ? 1 : d.a) < 0.02) continue;
      d.r = Math.max(rMin, d.r);
      out.push(d);
    }
    out.sort(function (a, b) { return a.z - b.z; });
    return out;
  }

  // ---------- states ----------
  // spin 转速 / wob 起伏幅度 / gapMul 带宽倍数（约 1 = 四分之一个球面）
  var BASE = { lanes: 8, laneGap: 0.067, segs: 84 };
  var STATES = {
    breathing:  { spin: 0.30, wob: 0.60, gapMul: 0.95 },
    working:    { spin: 0.70, wob: 1.00, gapMul: 0.90 },
    searching:  { spin: 1.00, wob: 0.80, gapMul: 0.85 },
    solving:    { spin: 0.90, wob: 1.40, gapMul: 1.05 },
    listening:  { spin: 0.45, wob: 1.70, gapMul: 0.90 },
    connecting: { spin: 0.85, wob: 0.95, gapMul: 0.95 },
    weaving:    { spin: 0.70, wob: 1.45, gapMul: 1.10 },
    composing:  { spin: 0.55, wob: 1.10, gapMul: 1.00 },
    afterglow:  { spin: 0.18, wob: 0.72, gapMul: 0.98 },
    shaping:    { spin: 0.25, wob: 0.80, gapMul: 1.00 }
  };
  var PARAM_KEYS = ["spin", "wob", "gapMul"];
  var STATE_KEYS = ["breathing", "working", "searching", "solving", "listening", "connecting", "weaving", "composing", "afterglow", "shaping"];

  function paramsOf(s) {
    var out = {};
    for (var i = 0; i < PARAM_KEYS.length; i++) out[PARAM_KEYS[i]] = s[PARAM_KEYS[i]];
    return out;
  }
  function lerpParams(a, b, e) {
    var out = {};
    for (var i = 0; i < PARAM_KEYS.length; i++) {
      var k = PARAM_KEYS[i];
      out[k] = a[k] + (b[k] - a[k]) * e;
    }
    return out;
  }

  // ---------- 单帧：大圆系带 ----------
  function frameOrb(size, t, p, swell, yaw, bandYaw) {
    var cx = size / 2, cy = size / 2;
    var R = (size / 2) * 0.78;
    var rs = Math.pow(size / 300, 0.62);
    var pt = makeProj(yaw, 0.3, cx, cy, 1);

    var ta = 0.55 + 0.25 * Math.sin(t * 0.18);
    var ux = Math.cos(bandYaw), uy = 0, uz = Math.sin(bandYaw);
    var vx = -uz * Math.sin(ta), vy = Math.cos(ta), vz = ux * Math.sin(ta);
    var nx = uy * vz - uz * vy;
    var ny = uz * vx - ux * vz;
    var nz = ux * vy - uy * vx;

    // 过渡：带面鼓开 + 点径微胀 + 亮度上浮
    var gape = 1 + 0.34 * swell;
    var fat = 1 + 0.18 * swell;
    var glow = 0.18 * swell;
    var laneGap = BASE.laneGap * p.gapMul * gape;

    var dots = [];
    for (var w = 0; w < BASE.lanes; w++) {
      var laneOff = (w - (BASE.lanes - 1) / 2) * laneGap;
      var edge = Math.abs(w - (BASE.lanes - 1) / 2) / Math.max(1, (BASE.lanes - 1) / 2);
      for (var k = 0; k < BASE.segs; k++) {
        var a = (k / BASE.segs) * 2 * Math.PI;
        var wob =
          (0.16 * Math.sin(a * 3 - t * 1.7 + w * 0.22) + 0.07 * Math.sin(a * 5 + t * 1.1)) *
          (p.wob + 0.55 * swell);
        var off = laneOff + wob;
        var x = ux * Math.cos(a) + vx * Math.sin(a) + nx * off;
        var y = uy * Math.cos(a) + vy * Math.sin(a) + ny * off;
        var z = uz * Math.cos(a) + vz * Math.sin(a) + nz * off;
        var l = Math.sqrt(x * x + y * y + z * z);
        var q = pt((x / l) * R, (y / l) * R, (z / l) * R);
        var depth = (q[2] / R + 1) / 2;
        dots.push({
          x: q[0],
          y: q[1],
          z: q[2],
          r: (1.05 + 1.55 * depth) * (1 - 0.22 * edge) * rs * fat * 1.3,
          white: (0.50 - 0.42 * depth + 0.16 * edge) - glow,
          a: Math.min(1, (0.38 + 0.62 * depth) * (1 + 0.12 * swell))
        });
      }
    }
    return finalize(dots, 0.4);
  }

  // ---------- runtime ----------
  var canvas = null, ctx = null, size = 0, dpr = 1;
  var state = "breathing";
  var tween = null;
  var TRANS_S = 1.8;
  var running = false, raf = 0;
  var t0 = performance.now() / 1000;
  var yawPhase = 0, bandPhase = 0, lastStep = null;

  function effAt(nowSec) {
    if (!tween) return { p: paramsOf(STATES[state]), swell: 0, e: 0 };
    var k = (nowSec - tween.start) / tween.dur;
    if (k >= 1) {
      tween = null;
      return { p: paramsOf(STATES[state]), swell: 0, e: 0 };
    }
    var e = smooth01(k);
    return { p: lerpParams(tween.from, tween.to, e), swell: Math.sin(Math.PI * e), e: e };
  }

  // 转速逐帧积分：过渡时额外加一点转速（正弦包络，不反向），
  // 切换只改变角速度，相位永远连续。
  function advance(nowSec, p, e) {
    if (lastStep === null) lastStep = nowSec;
    var dt = Math.max(0, Math.min(0.12, nowSec - lastStep));
    lastStep = nowSec;
    var extra = 1.10 * Math.sin(Math.PI * e);
    yawPhase += dt * (0.12 + 0.55 * p.spin + extra);
    bandPhase += dt * (0.20 + 0.80 * p.spin);
    return { yaw: yawPhase, band: bandPhase };
  }

  function drawFrame(targetCtx, cssSize, tSec, eff, ph, alpha) {
    targetCtx.globalAlpha = alpha == null ? 1 : alpha;
    paint(targetCtx, frameOrb(cssSize, tSec, eff.p, eff.swell, ph.yaw, ph.band));
    targetCtx.globalAlpha = 1;
  }

  function loop() {
    var now = performance.now();
    var nowSec = now / 1000;
    var tReal = nowSec - t0;
    var eff = effAt(nowSec);
    var ph = advance(nowSec, eff.p, eff.e);
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, size, size);
    drawFrame(ctx, size, tReal, eff, ph, 1);
    if (running) raf = requestAnimationFrame(loop);
  }

  function mount(canvasId, cssSize) {
    canvas = document.getElementById(canvasId);
    if (!canvas) return false;
    size = cssSize;
    dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(size * dpr);
    canvas.height = Math.round(size * dpr);
    canvas.style.width = size + "px";
    canvas.style.height = size + "px";
    ctx = canvas.getContext("2d");
    if (!ctx) return false;
    running = true;
    loop();
    return true;
  }

  function setState(s) {
    if (!STATES[s] || s === state) return;
    var nowSec = performance.now() / 1000;
    var cur = effAt(nowSec).p;
    state = s;
    tween = { from: cur, to: paramsOf(STATES[s]), start: nowSec, dur: TRANS_S };
  }

  function lifeNumber(value, fallback) {
    var n = Number(value);
    return isFinite(n) ? Math.min(1, Math.max(0, n)) : fallback;
  }

  function setLife(v) {
    v = v || {};
    var fatigue = lifeNumber(v.fatigue, 0.2);
    var arousal = lifeNumber(v.arousal, 0.24);
    var valence = lifeNumber(v.valence, 0.05);
    var afterglow = lifeNumber(v.afterglow, 0);
    var spin = 0.14 + (1 - fatigue) * 0.24 + arousal * 0.12;
    var wob = 0.32 + (1 - fatigue) * 0.38 + afterglow * 0.22;
    var gap = 0.94 + valence * 0.06;
    var voice = v.voice_active === true;
    var energy = lifeNumber(v.voice_energy, 0);
    if (voice) {
      spin += 0.18 + energy * 0.42;
      wob += 0.30 + energy * 0.58;
      gap += 0.03 + energy * 0.05;
    }
    STATES.breathing = { spin: spin, wob: wob, gapMul: gap };
    STATES.afterglow = { spin: spin * 0.65, wob: wob * 1.05, gapMul: gap };
    STATES.listening = { spin: spin + 0.10 + energy * 0.16, wob: wob + 0.30 + energy * 0.28, gapMul: gap * 0.98 };
    STATES.solving = { spin: spin + 0.06 + energy * 0.10, wob: wob + 0.20 + energy * 0.24, gapMul: gap * 1.02 };
    STATES.composing = { spin: spin + 0.04 + energy * 0.08, wob: wob + 0.12 + energy * 0.18, gapMul: gap };
    if (state !== "breathing" && state !== "afterglow" && state !== "listening" && state !== "solving" && state !== "composing") return;
    var nowSec = performance.now() / 1000;
    tween = { from: effAt(nowSec).p, to: paramsOf(STATES[state]), start: nowSec, dur: TRANS_S };
  }

  // 离线出帧：与运行时完全同一套积分与参数渐变。
  function capture(timeline, cssSize, fps) {
    cssSize = cssSize || 200;
    fps = fps || 10;
    var segs = [];
    var total = 0;
    for (var i = 0; i < timeline.length; i++) {
      var seg = timeline[i];
      segs.push({
        state: seg.state,
        trans: seg.trans || 0,
        start: total,
        prev: i > 0 ? timeline[i - 1].state : null
      });
      total += seg.dur;
    }
    var oc = document.createElement("canvas");
    oc.width = cssSize;
    oc.height = cssSize;
    var g = oc.getContext("2d");
    var n = Math.max(1, Math.round(total * fps));
    var yaw = 0, band = 0;
    var out = [];
    for (var fi = 0; fi < n; fi++) {
      var T = fi / fps;
      var sg = segs[0];
      for (var si = 0; si < segs.length; si++) {
        if (T >= segs[si].start) sg = segs[si];
      }
      var to = paramsOf(STATES[sg.state]);
      var eff;
      if (sg.prev && sg.trans > 0) {
        var k = (T - sg.start) / sg.trans;
        if (k < 1) {
          var e = smooth01(k);
          eff = { p: lerpParams(paramsOf(STATES[sg.prev]), to, e), swell: Math.sin(Math.PI * e), e: e };
        } else {
          eff = { p: to, swell: 0, e: 0 };
        }
      } else {
        eff = { p: to, swell: 0, e: 0 };
      }
      var dt = 1 / fps;
      var extra = 1.10 * Math.sin(Math.PI * eff.e);
      yaw += dt * (0.12 + 0.55 * eff.p.spin + extra);
      band += dt * (0.20 + 0.80 * eff.p.spin);

      g.fillStyle = "#1F1F1E";
      g.fillRect(0, 0, cssSize, cssSize);
      drawFrame(g, cssSize, T, eff, { yaw: yaw, band: band }, 1);
      out.push(oc.toDataURL("image/png"));
    }
    return out;
  }

  window.__zhimoOrb = {
    mount: mount,
    setState: setState,
    setLife: setLife,
    capture: capture,
    get state() { return state; }
  };
})();
