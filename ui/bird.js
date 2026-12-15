// The courier bird: swoops across the desktop, lands on the taskbar with your letter,
// waits to be clicked, then flies off. Drawn as SVG, animated with requestAnimationFrame.
import { courierSVG } from './bird-art.js';

const T = window.__TAURI__;
const invoke = (cmd, args) => (T ? T.core.invoke(cmd, args).catch(() => {}) : Promise.resolve());

let SCALE = 0.86;            // overall courier size (the eagle and dragon are bigger)
const ANCHOR = { x: 100, y: 112 }; // body centre inside the SVG box
const FEET = 57;             // body centre to toes
const DEG = Math.PI / 180;

const $ = (id) => document.getElementById(id);
const wrap = $('bird');
const part = (cls) => wrap.querySelector(`.${cls}`);
let P = {};
let courier = null;
// Draws the chosen courier (robin, eagle or dragon); all share the same rig of named parts.
function mount(kind) {
  kind = ['eagle', 'dragon'].includes(kind) ? kind : 'robin';
  if (kind === courier) return;
  courier = kind;
  SCALE = { robin: 0.86, eagle: 1.05, dragon: 1.12 }[kind];
  wrap.innerHTML = courierSVG(kind, { withLetter: true, uid: 'courier' });
  P = {
  wingOpen: part('wing-open'),
  wingOpenFlap: part('wing-open-flap'),
  wingFold: part('wing-fold'),
  wingFar: part('wing-far'),
  wingFarFlap: part('wing-far-flap'),
  legs: part('legs-inner'),
  head: part('head-tilt'),
  eyelid: part('eyelid'),
  tail: part('tail-flick'),
  letter: part('letter'),
  letterSwing: part('letter-swing'),
  };
}
mount('robin');
// Where the bird comes from and where it waits: 'left' or 'right' of the screen.
let side = { from: 'left', perch: 'right' };
const note = $('note');
const badge = $('badge');
const shadow = $('shadow');

// ------------------------------------------------------------------------------------------
// state
// ------------------------------------------------------------------------------------------

const bird = {
  mode: 'away',      // away | arriving | perched | leaving
  x: -300, y: 200,   // body centre, CSS px
  angle: 0,          // body pitch in degrees (+ = nose down when facing right)
  facing: 1,         // 1 = right, -1 = left
  flipT: 1,          // turning animation progress
  flipFrom: 1,
  phase: 0,          // wing beat phase
  flap: 1,           // 0 = wings folded, 1 = flying
  legOut: 0,         // 0 tucked, 1 standing
  hop: 0, hopV: 0,   // little vertical hops while perched
  squash: 0,
  swing: 0, swingV: 0, // letter pendulum
  vx: 0, vy: 0,
  headTilt: 0, headTarget: 0,
  blink: 0,
  tail: 0,
  carrying: true,
  hover: false,
};

let path = null;       // { pts: [{x,y,s}], length }
let travelled = 0;
let payload = null;    // what the bird is delivering
let queued = null;     // a delivery that came in while the bird was leaving
let afterLeave = null;
let timers = {};
let noteTimer = null;
let raf = 0;
let last = 0;

// ------------------------------------------------------------------------------------------
// paths
// ------------------------------------------------------------------------------------------

function bezier(p0, p1, p2, p3, t) {
  const u = 1 - t;
  return {
    x: u * u * u * p0[0] + 3 * u * u * t * p1[0] + 3 * u * t * t * p2[0] + t * t * t * p3[0],
    y: u * u * u * p0[1] + 3 * u * u * t * p1[1] + 3 * u * t * t * p2[1] + t * t * t * p3[1],
  };
}

function buildPath(segments) {
  const pts = [];
  let s = 0;
  for (const seg of segments) {
    for (let i = pts.length ? 1 : 0; i <= 90; i++) {
      const p = bezier(...seg, i / 90);
      if (pts.length) {
        const q = pts[pts.length - 1];
        s += Math.hypot(p.x - q.x, p.y - q.y);
      }
      pts.push({ x: p.x, y: p.y, s });
    }
  }
  return { pts, length: s };
}

function sample(pathObj, s) {
  const pts = pathObj.pts;
  s = Math.max(0, Math.min(pathObj.length, s));
  let lo = 0, hi = pts.length - 1;
  while (hi - lo > 1) {
    const mid = (lo + hi) >> 1;
    if (pts[mid].s < s) lo = mid; else hi = mid;
  }
  const a = pts[lo], b = pts[hi];
  const t = b.s === a.s ? 0 : (s - a.s) / (b.s - a.s);
  return { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t, dx: b.x - a.x, dy: b.y - a.y };
}

const perchRight = () => side.perch !== 'left';

function perchPoint() {
  const W = innerWidth, H = innerHeight;
  return { x: perchRight() ? W - 150 : 150, y: H - FEET * SCALE - 1 };
}

/** Mirrors a path drawn as if flying in from the left, when the bird comes from the right. */
function mirrored(segments, flip) {
  const W = innerWidth;
  return flip ? segments.map((seg) => seg.map(([x, y]) => [W - x, y])) : segments;
}

function arrivalPath() {
  const W = innerWidth, H = innerHeight;
  const fromRight = side.from === 'right';
  const p = perchPoint();
  // Work in a frame where the bird always enters from the left.
  const px = fromRight ? W - p.x : p.x;
  const far = px > W / 2;
  const segments = far
    // A long dive from the upper left, a swoop back up, then a drop onto the far perch.
    ? [
      [[-160, H * 0.16], [W * 0.16, H * 0.0], [W * 0.26, H * 0.82], [W * 0.48, H * 0.76]],
      [[W * 0.48, H * 0.76], [W * 0.62, H * 0.72], [W * 0.66, H * 0.36], [W * 0.78, H * 0.40]],
      [[W * 0.78, H * 0.40], [W * 0.88, H * 0.44], [px - 70, p.y - 110], [px, p.y]],
    ]
    // Same side: dive across, loop back over the desktop, and land near where it came in.
    : [
      [[-160, H * 0.16], [W * 0.18, H * 0.0], [W * 0.3, H * 0.8], [W * 0.52, H * 0.72]],
      [[W * 0.52, H * 0.72], [W * 0.7, H * 0.66], [W * 0.72, H * 0.28], [W * 0.56, H * 0.3]],
      [[W * 0.56, H * 0.3], [W * 0.36, H * 0.32], [px + 70, p.y - 110], [px, p.y]],
    ];
  return buildPath(mirrored(segments, fromRight));
}

function departurePath() {
  const W = innerWidth;
  const p = { x: bird.x, y: bird.y };
  // Leaves off the nearest edge: up and away to the side it waited on.
  const d = perchRight() ? 1 : -1;
  const edge = d > 0 ? W + 220 : -220;
  return buildPath([
    [[p.x, p.y], [p.x + 30 * d, p.y - 90], [p.x + 120 * d, p.y - 260], [edge, p.y - 470]],
  ]);
}

// ------------------------------------------------------------------------------------------
// sound: a tiny synthesized chirp
// ------------------------------------------------------------------------------------------

let audio = null;
function chirp() {
  if (courier === 'eagle') return screech();
  if (courier === 'dragon') return roar();
  try {
    audio = audio || new AudioContext();
    if (audio.state === 'suspended') audio.resume();
    const now = audio.currentTime + 0.02;
    const notes = [[0, 3300, 4400], [0.12, 3700, 4900], [0.23, 3100, 4200], [0.42, 2900, 3600]];
    for (const [t, f0, f1] of notes) {
      const o = audio.createOscillator();
      const g = audio.createGain();
      o.type = 'sine';
      o.frequency.setValueAtTime(f0, now + t);
      o.frequency.exponentialRampToValueAtTime(f1, now + t + 0.045);
      o.frequency.exponentialRampToValueAtTime(f0 * 0.92, now + t + 0.085);
      g.gain.setValueAtTime(0.0001, now + t);
      g.gain.exponentialRampToValueAtTime(0.06, now + t + 0.012);
      g.gain.exponentialRampToValueAtTime(0.0001, now + t + 0.095);
      o.connect(g).connect(audio.destination);
      o.start(now + t);
      o.stop(now + t + 0.11);
    }
  } catch {}
}

// The eagle's call: a thin, falling kee-kee-kee.
function screech() {
  try {
    audio = audio || new AudioContext();
    if (audio.state === 'suspended') audio.resume();
    const now = audio.currentTime + 0.02;
    for (const [t, len] of [[0, 0.16], [0.2, 0.14], [0.37, 0.42]]) {
      const o = audio.createOscillator();
      const vib = audio.createOscillator();
      const vibGain = audio.createGain();
      const g = audio.createGain();
      const f = audio.createBiquadFilter();
      o.type = 'sawtooth';
      f.type = 'bandpass'; f.frequency.value = 2600; f.Q.value = 3;
      vib.frequency.value = 38; vibGain.gain.value = 90;
      vib.connect(vibGain).connect(o.frequency);
      o.frequency.setValueAtTime(2900, now + t);
      o.frequency.exponentialRampToValueAtTime(2100, now + t + len);
      g.gain.setValueAtTime(0.0001, now + t);
      g.gain.exponentialRampToValueAtTime(0.05, now + t + 0.02);
      g.gain.exponentialRampToValueAtTime(0.0001, now + t + len);
      o.connect(f).connect(g).connect(audio.destination);
      o.start(now + t); vib.start(now + t);
      o.stop(now + t + len + 0.02); vib.stop(now + t + len + 0.02);
    }
  } catch {}
}

// The dragon's call: a low, rumbling growl that swells and dies away, with a hiss of breath.
function roar() {
  try {
    audio = audio || new AudioContext();
    if (audio.state === 'suspended') audio.resume();
    const now = audio.currentTime + 0.02;
    const len = 1.1;
    const out = audio.createGain();
    out.gain.setValueAtTime(0.0001, now);
    out.gain.exponentialRampToValueAtTime(0.09, now + 0.18);
    out.gain.exponentialRampToValueAtTime(0.05, now + 0.6);
    out.gain.exponentialRampToValueAtTime(0.0001, now + len);
    const lp = audio.createBiquadFilter();
    lp.type = 'lowpass'; lp.frequency.setValueAtTime(500, now); lp.frequency.exponentialRampToValueAtTime(220, now + len); lp.Q.value = 4;
    lp.connect(out).connect(audio.destination);
    // two detuned saws, roughened by a fast wobble, falling in pitch
    const rough = audio.createOscillator(); const roughGain = audio.createGain();
    rough.frequency.value = 31; roughGain.gain.value = 18; rough.connect(roughGain);
    for (const f0 of [92, 97]) {
      const o = audio.createOscillator();
      o.type = 'sawtooth';
      o.frequency.setValueAtTime(f0, now);
      o.frequency.exponentialRampToValueAtTime(f0 * 0.62, now + len);
      roughGain.connect(o.frequency);
      o.connect(lp); o.start(now); o.stop(now + len + 0.05);
    }
    rough.start(now); rough.stop(now + len + 0.05);
    // breath: filtered noise
    const n = audio.createBuffer(1, Math.floor(audio.sampleRate * len), audio.sampleRate);
    const d = n.getChannelData(0);
    for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
    const src = audio.createBufferSource(); src.buffer = n;
    const bp = audio.createBiquadFilter(); bp.type = 'bandpass'; bp.frequency.value = 900; bp.Q.value = 0.7;
    const ng = audio.createGain();
    ng.gain.setValueAtTime(0.0001, now);
    ng.gain.exponentialRampToValueAtTime(0.035, now + 0.25);
    ng.gain.exponentialRampToValueAtTime(0.0001, now + len);
    src.connect(bp).connect(ng).connect(audio.destination);
    src.start(now); src.stop(now + len);
  } catch {}
}

// ------------------------------------------------------------------------------------------
// behaviours
// ------------------------------------------------------------------------------------------

let sizeWait = null; // a letter held back until the window knows its size

function deliver(p, sized = false) {
  if (bird.mode === 'leaving') {
    queued = p;
    return;
  }
  if (!sized && (innerWidth < 300 || innerHeight < 200)) {
    // Just shown: on Linux the page learns the window's size a moment after the letter arrives.
    // Planning the flight before then sends the bird to a spot off the top-left of the screen.
    const first = !sizeWait;
    sizeWait = p;
    if (first) {
      const t0 = performance.now();
      const again = () => {
        if ((innerWidth >= 300 && innerHeight >= 200) || performance.now() - t0 > 3000) {
          const q = sizeWait;
          sizeWait = null;
          deliver(q, true);
        } else setTimeout(again, 30);
      };
      setTimeout(again, 30);
    }
    return;
  }
  payload = p;
  if (p.theme) document.documentElement.dataset.theme = p.theme;
  if (p.rounded !== undefined) document.documentElement.dataset.rounded = p.rounded ? 'on' : 'off';
  if (bird.mode === 'perched') {
    // Another letter while waiting: a happy hop, and an updated note.
    hop(9);
    if (p.chirp) chirp();
    showNote(true);
    return;
  }
  if (bird.mode === 'arriving') return; // the note will show this payload on landing

  // Take off from beyond the chosen edge of the screen.
  mount(p.courier);
  side = { from: p.flyFrom === 'right' ? 'right' : 'left', perch: p.perch === 'left' ? 'left' : 'right' };
  note.classList.toggle('right-side', !perchRight());
  path = arrivalPath();
  travelled = 0;
  Object.assign(bird, {
    mode: 'arriving', facing: side.from === 'right' ? -1 : 1, flipT: 1, flipFrom: side.from === 'right' ? -1 : 1, flap: 1, legOut: 0, carrying: true,
    angle: 10, swing: 0, swingV: 0, hop: 0, hopV: 0, squash: 0, vx: 0, vy: 0, hover: false,
  });
  const start = sample(path, 0);
  bird.x = start.x;
  bird.y = start.y;
  P.letter.style.opacity = 1;
  wrap.hidden = false;
  wrap.classList.remove('clickable');
  hideNote(true);
  start_();
}

function land() {
  bird.mode = 'perched';
  bird.squash = 1;      // touchdown squash
  bird.flap = 0;
  if (payload?.chirp) chirp();
  // Turn to face the desktop after settling.
  setTimeout(() => bird.mode === 'perched' && turn(perchRight() ? -1 : 1), 380);
  setTimeout(() => {
    if (bird.mode !== 'perched') return;
    wrap.classList.add('clickable');
    showNote(true);
  }, 650);
  scheduleIdle();
}

function turn(dir) {
  if (bird.facing === dir) return;
  bird.flipFrom = bird.facing;
  bird.facing = dir;
  bird.flipT = 0;
  hop(5);
}

/** In the air, the bird faces the way it is flying (it turns when a loop doubles back). */
function faceFlight(dx) {
  const dir = dx > 0.4 ? 1 : dx < -0.4 ? -1 : 0;
  if (!dir || dir === bird.facing || bird.flipT < 1) return;
  bird.flipFrom = bird.facing;
  bird.facing = dir;
  bird.flipT = 0;
}

function hop(strength) {
  if (bird.mode !== 'perched') return;
  bird.hopV = -strength * 32;
}

function leave({ dropLetter }) {
  if (bird.mode === 'leaving' || bird.mode === 'away') return;
  clearIdle();
  hideNote(true);
  wrap.classList.remove('clickable');
  invoke('bird_hitbox', { rect: null });
  if (dropLetter) {
    bird.carrying = false;
    P.letter.style.opacity = 0; // handed over
  }
  const go = () => {
    bird.mode = 'leaving';
    path = departurePath();
    travelled = 0;
    bird.flap = 1;
    afterLeave = () => {
      bird.mode = 'away';
      wrap.hidden = true;
      shadow.style.opacity = 0;
      stop_();
      payload = null;
      if (queued) {
        const q = queued;
        queued = null;
        deliver(q);
      } else {
        invoke('bird_gone');
      }
    };
  };
  const away = perchRight() ? 1 : -1;
  if (bird.facing !== away) {
    turn(away);
    setTimeout(go, 260);
  } else {
    go();
  }
}

// little idle habits while waiting on the taskbar
function scheduleIdle() {
  clearIdle();
  const every = (name, min, max, fn) => {
    const tick = () => {
      timers[name] = setTimeout(() => {
        if (bird.mode === 'perched') fn();
        tick();
      }, min + Math.random() * (max - min));
    };
    tick();
  };
  every('blink', 2200, 5200, () => (bird.blink = 1));
  every('tilt', 2500, 6500, () => (bird.headTarget = (Math.random() * 26 - 14)));
  every('tail', 4000, 9000, () => (bird.tail = 1));
  every('hop', 9000, 20000, () => hop(4 + Math.random() * 3));
}
function clearIdle() {
  for (const t of Object.values(timers)) clearTimeout(t);
  timers = {};
}

// ------------------------------------------------------------------------------------------
// the note
// ------------------------------------------------------------------------------------------

function showNote(expanded) {
  if (!payload || bird.mode !== 'perched') return;
  clearTimeout(noteTimer);
  const n = payload.count || 1;
  $('note-title').textContent = payload.whileAway
    ? (n === 1 ? 'While you were away…' : `${n} letters came while you were away`)
    : (n === 1 ? 'A letter for you!' : `${n} letters for you!`);
  // With several post boxes, say which one it came to.
  if (payload.account) $('note-title').textContent = `${n === 1 ? 'A letter' : `${n} letters`} for ${payload.account}`;
  // While the mailbox is sealed the bird doesn't say who wrote or what about.
  $('note-from').textContent = payload.locked || !payload.from
    ? (payload.locked ? 'Your mailbox is sealed' : '')
    : n === 1 ? `From ${payload.from}` : `Latest from ${payload.from}`;
  $('note-subject').textContent = payload.subject && !payload.locked ? `“${payload.subject}”` : '';
  $('badge-count').textContent = n > 9 ? '9+' : String(n);
  if (expanded) {
    note.classList.remove('out');
    note.hidden = false;
    badge.hidden = true;
    noteTimer = setTimeout(() => {
      if (!bird.hover) collapseNote();
    }, 8000);
  }
  requestAnimationFrame(updateHitbox);
}

function collapseNote() {
  if (note.hidden) return;
  note.classList.add('out');
  setTimeout(() => {
    note.hidden = true;
    note.classList.remove('out');
    if (bird.mode === 'perched') badge.hidden = false;
    updateHitbox();
  }, 240);
}

function hideNote(now) {
  clearTimeout(noteTimer);
  badge.hidden = true;
  if (now) note.hidden = true;
}

function placeNote() {
  const p = perchPoint();
  const w = note.offsetWidth || 270;
  const h = note.offsetHeight || 120;
  note.style.left = `${Math.round(perchRight() ? p.x - w - 112 : p.x + 112)}px`;
  note.style.top = `${Math.round(p.y - h - 46)}px`;
  badge.style.left = `${Math.round(perchRight() ? p.x - 24 : p.x - 6)}px`;
  badge.style.top = `${Math.round(p.y - 104)}px`;
}

function updateHitbox() {
  if (bird.mode !== 'perched') return;
  placeNote();
  const rects = [wrap.getBoundingClientRect()];
  if (!note.hidden) rects.push(note.getBoundingClientRect());
  if (!badge.hidden) rects.push(badge.getBoundingClientRect());
  // The bird's box is generous (it includes room for raised wings), so trim it to the body.
  const b = rects[0];
  rects[0] = { left: b.left + b.width * 0.18, right: b.right - b.width * 0.12, top: b.top + b.height * 0.35, bottom: b.bottom };
  const left = Math.min(...rects.map((r) => r.left));
  const top = Math.min(...rects.map((r) => r.top));
  const right = Math.max(...rects.map((r) => r.right));
  const bottom = Math.max(...rects.map((r) => r.bottom));
  invoke('bird_hitbox', { rect: [left, top, right - left, bottom - top] });
}

function setHover(on) {
  if (bird.hover === on || bird.mode !== 'perched') return;
  bird.hover = on;
  note.classList.toggle('hover', on);
  if (on) {
    bird.headTarget = -12;
    hop(4);
    showNote(true);
  } else {
    clearTimeout(noteTimer);
    noteTimer = setTimeout(collapseNote, 2500);
  }
}

// ------------------------------------------------------------------------------------------
// the frame loop
// ------------------------------------------------------------------------------------------

const lerp = (a, b, t) => a + (b - a) * t;
const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const ease = (v, target, rate, dt) => v + (target - v) * Math.min(1, rate * dt);

function start_() {
  if (raf) return;
  last = performance.now();
  raf = requestAnimationFrame(frame);
}
function stop_() {
  cancelAnimationFrame(raf);
  raf = 0;
}

function frame(now) {
  raf = requestAnimationFrame(frame);
  let dt = (now - last) / 1000;
  last = now;
  if (dt > 0.05) dt = 0.05; // after a hiccup, don't teleport
  if (bird.mode === 'perched' && !bird.hover && dt < 0.03 && (frame.skip ^= 1)) return; // perched: ~30 fps is plenty
  step(dt, now / 1000);
  render(now / 1000);
}
frame.skip = 0;

function step(dt, t) {
  const prevVx = bird.vx;

  if (bird.mode === 'arriving' || bird.mode === 'leaving') {
    const remaining = path.length - travelled;
    const here = sample(path, travelled);
    const len = Math.hypot(here.dx, here.dy) || 1;
    const slope = here.dy / len; // + when diving
    const base = Math.max(760, innerWidth * 0.5);
    let speed = base * (1 + 0.5 * slope); // gravity: faster in a dive
    if (bird.mode === 'arriving') speed *= Math.pow(clamp(remaining / 300, 0.16, 1), 0.75); // brake for landing
    else speed *= clamp(0.35 + travelled / 220, 0.35, 1.15); // ease into take-off
    travelled = Math.min(path.length, travelled + speed * dt);
    const p = sample(path, travelled);
    bird.vx = (p.x - bird.x) / dt;
    bird.vy = (p.y - bird.y) / dt;
    bird.x = p.x;
    bird.y = p.y;
    faceFlight(p.dx);

    // pitch follows the path, then flares nose-up to land
    let target = clamp(Math.atan2(p.dy, Math.abs(p.dx) || 0.001) / DEG, -42, 48);
    const landing = bird.mode === 'arriving' ? clamp(1 - remaining / 170, 0, 1) : 0;
    target = lerp(target, -22, landing);
    bird.angle = ease(bird.angle, target, 7, dt);

    // wings: flap hard when climbing or braking, glide in a dive
    const glide = clamp((slope - 0.25) / 0.4, 0, 1) * (1 - landing);
    const freq = lerp(lerp(5.2, 7.5, clamp(-slope * 2, 0, 1)), 8.5, landing);
    bird.phase += dt * Math.PI * 2 * lerp(freq, 1.2, glide);
    bird.glide = glide;
    bird.legOut = ease(bird.legOut, landing > 0.35 ? 1 : 0, 9, dt);

    if (travelled >= path.length - 0.5) {
      if (bird.mode === 'arriving') land();
      else if (afterLeave) {
        const fn = afterLeave;
        afterLeave = null;
        fn();
        return;
      }
    }
  } else if (bird.mode === 'perched') {
    bird.vx = 0;
    bird.vy = 0;
    bird.angle = ease(bird.angle, 0, 10, dt);
    bird.legOut = ease(bird.legOut, 1, 12, dt);
    // hops
    bird.hopV += 2200 * dt;
    bird.hop += bird.hopV * dt;
    if (bird.hop > 0) {
      if (bird.hopV > 200) bird.squash = Math.min(1, bird.hopV / 700);
      bird.hop = 0;
      bird.hopV = 0;
    }
    bird.headTilt = ease(bird.headTilt, bird.headTarget, 6, dt);
  }

  bird.flap = ease(bird.flap, bird.mode === 'perched' ? 0 : 1, 14, dt);
  bird.squash = Math.max(0, bird.squash - dt * 4.5);
  bird.blink = Math.max(0, bird.blink - dt * 7);
  bird.tail = Math.max(0, bird.tail - dt * 3);
  if (bird.flipT < 1) bird.flipT = Math.min(1, bird.flipT + dt * 4.5);

  // the letter swings like a pendulum from the beak
  const ax = (bird.vx - prevVx) / Math.max(dt, 0.001);
  const torque = -55 * bird.swing - 5 * bird.swingV - ax * 0.012 * bird.facing;
  bird.swingV += torque * dt;
  bird.swing = clamp(bird.swing + bird.swingV * dt * 6, -38, 38);
  if (bird.mode === 'perched') bird.swing += Math.sin(t * 1.6) * 0.04; // a whisper of breeze
}

function render(t) {
  // turning around: squash through zero width
  const flip = bird.flipT < 1
    ? lerp(bird.flipFrom, bird.facing, 0.5 - 0.5 * Math.cos(bird.flipT * Math.PI))
    : bird.facing;
  const breathe = bird.mode === 'perched' ? 1 + 0.014 * Math.sin(t * 2.6) : 1;
  const sq = bird.squash;
  const sx = SCALE * flip * (1 + 0.12 * sq);
  const sy = SCALE * breathe * (1 - 0.14 * sq);
  const bob = bird.flap > 0.5 ? -3.5 * Math.sin(bird.phase) : 0;
  const y = bird.y + bird.hop + bob + (1 - breathe) * -20;
  wrap.style.transform =
    `translate(${(bird.x - ANCHOR.x).toFixed(1)}px, ${(y - ANCHOR.y).toFixed(1)}px) rotate(${(bird.angle * Math.sign(flip || 1)).toFixed(2)}deg) scale(${sx.toFixed(3)}, ${sy.toFixed(3)})`;

  // wings
  const flying = bird.flap;
  P.wingOpen.style.opacity = flying > 0.35 ? 1 : 0;
  P.wingFar.style.opacity = flying > 0.35 ? 1 : 0;
  P.wingFold.style.opacity = flying > 0.35 ? 0 : 1;
  const beat = Math.cos(bird.phase);
  const glide = bird.glide || 0;
  const s = lerp(beat, 0.42 + 0.06 * Math.sin(bird.phase * 3), glide);
  const sweep = lerp(-6 + 14 * Math.sin(bird.phase), -14, glide);
  P.wingOpenFlap.setAttribute('transform', `rotate(${sweep.toFixed(1)}) scale(1 ${s.toFixed(3)})`);
  const sFar = lerp(Math.cos(bird.phase - 0.4), 0.5, glide) * 0.92;
  P.wingFarFlap.setAttribute('transform', `rotate(${(sweep - 8).toFixed(1)}) scale(0.9 ${sFar.toFixed(3)})`);

  // legs tuck back in flight
  const lo = bird.legOut;
  P.legs.setAttribute('transform', `rotate(${lerp(62, 0, lo).toFixed(1)}) scale(1 ${lerp(0.45, 1, lo).toFixed(3)})`);

  // head, eye, tail, letter
  P.head.setAttribute('transform', `rotate(${bird.headTilt.toFixed(1)})`);
  const lid = bird.blink > 0 ? Math.sin(bird.blink * Math.PI) : 0;
  P.eyelid.setAttribute('transform', `translate(9 -11.4) scale(1 ${lid.toFixed(2)}) translate(-9 11.4)`);
  P.tail.setAttribute('transform', `rotate(${(-14 * Math.sin(bird.tail * Math.PI)).toFixed(1)})`);
  P.letterSwing.setAttribute('transform', `rotate(${(bird.swing - bird.angle).toFixed(1)})`);

  // shadow on the taskbar edge, sharper as the bird gets closer
  const ground = innerHeight - 2;
  const feetY = y + FEET * SCALE;
  const h = Math.max(0, ground - feetY);
  const k = clamp(1 - h / 320, 0, 1);
  shadow.style.opacity = (k * 0.55).toFixed(2);
  shadow.style.transform = `translate(${bird.x.toFixed(1)}px, ${ground}px) scale(${(0.5 + 0.5 * k).toFixed(2)}, 1)`;
}

// ------------------------------------------------------------------------------------------
// input
// ------------------------------------------------------------------------------------------

function onActivate(e) {
  if (bird.mode !== 'perched') return;
  e.preventDefault();
  invoke('bird_clicked');
  hop(7);
  setTimeout(() => leave({ dropLetter: true }), 120);
}
wrap.addEventListener('click', onActivate);
note.addEventListener('click', onActivate);
badge.addEventListener('click', onActivate);
for (const el of [wrap, note, badge]) {
  el.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    if (bird.mode !== 'perched') return;
    invoke('bird_shoo');
    leave({ dropLetter: false });
  });
  el.addEventListener('mouseenter', () => setHover(true));
}
document.addEventListener('mouseleave', () => setHover(false));
addEventListener('resize', () => bird.mode === 'perched' && updateHitbox());

if (T) {
  // This page is created when a letter arrives; tell the app once we're listening.
  Promise.all([
    T.event.listen('bird:deliver', (e) => deliver(e.payload)),
    T.event.listen('bird:leave', () => leave({ dropLetter: true })),
    T.event.listen('bird:hover', (e) => setHover(!!e.payload)),
  ]).then(() => invoke('bird_ready'));
} else {
  // Opened in a normal browser (for design work): deliver a pretend letter.
  window.birdDemo = {
    deliver: (p = {}) => deliver({ count: 1, from: 'Juniper Hale', subject: 'Saturday morning at the corner café?', chirp: false, ...p }),
    leave: () => leave({ dropLetter: true }),
    pause: () => stop_(),
    resume: () => start_(),
    state: bird,
  };
  setTimeout(() => window.birdDemo.deliver(), 400);
}
