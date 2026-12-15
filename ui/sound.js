// Little sound effects, all synthesized on the spot (no audio files): paper, wax, wings.
// Quiet by design, and switched off entirely with sound.enabled = false.
// The fantasy theme gets heavier versions (iron and stone rather than paper and cork).

let ctx = null;
let noiseBuf = null;

export const sound = { enabled: true, theme: 'cafe' };

function ac() {
  if (!sound.enabled) return null;
  try {
    ctx = ctx || new AudioContext();
    if (ctx.state === 'suspended') ctx.resume();
    if (!noiseBuf) {
      noiseBuf = ctx.createBuffer(1, ctx.sampleRate * 2, ctx.sampleRate);
      const d = noiseBuf.getChannelData(0);
      for (let i = 0; i < d.length; i++) d[i] = Math.random() * 2 - 1;
    }
    return ctx;
  } catch {
    return null;
  }
}

// a burst of filtered noise with a simple attack/decay envelope
function noise(a, { at = 0, len = 0.2, type = 'bandpass', freq = 1200, freqTo, q = 0.8, gain = 0.1, attack = 0.01 } = {}) {
  const t = a.currentTime + 0.01 + at;
  const src = a.createBufferSource();
  src.buffer = noiseBuf;
  const f = a.createBiquadFilter();
  f.type = type; f.Q.value = q;
  f.frequency.setValueAtTime(freq, t);
  if (freqTo) f.frequency.exponentialRampToValueAtTime(freqTo, t + len);
  const g = a.createGain();
  g.gain.setValueAtTime(0.0001, t);
  g.gain.exponentialRampToValueAtTime(gain, t + attack);
  g.gain.exponentialRampToValueAtTime(0.0001, t + len);
  src.connect(f).connect(g).connect(a.destination);
  src.start(t, Math.random() * 1.5);
  src.stop(t + len + 0.05);
}

// a single tone that falls in pitch and fades
function tone(a, { at = 0, len = 0.2, freq = 200, freqTo, type = 'sine', gain = 0.1, attack = 0.005 } = {}) {
  const t = a.currentTime + 0.01 + at;
  const o = a.createOscillator();
  o.type = type;
  o.frequency.setValueAtTime(freq, t);
  if (freqTo) o.frequency.exponentialRampToValueAtTime(freqTo, t + len);
  const g = a.createGain();
  g.gain.setValueAtTime(0.0001, t);
  g.gain.exponentialRampToValueAtTime(gain, t + attack);
  g.gain.exponentialRampToValueAtTime(0.0001, t + len);
  o.connect(g).connect(a.destination);
  o.start(t);
  o.stop(t + len + 0.05);
}

const heavy = () => sound.theme === 'fantasy';

/** A sheet of paper sliding: opening a letter, a sheet going into its envelope. */
export function paper(at = 0) {
  const a = ac(); if (!a) return;
  noise(a, { at, len: 0.28, freq: 2400, freqTo: 1100, q: 0.6, gain: 0.05, attack: 0.06 });
  noise(a, { at: at + 0.05, len: 0.18, type: 'highpass', freq: 4200, gain: 0.018, attack: 0.04 });
}

/** The envelope flap folding down. */
export function fold(at = 0) {
  const a = ac(); if (!a) return;
  noise(a, { at, len: 0.12, freq: 1600, freqTo: 600, q: 0.9, gain: 0.05, attack: 0.03 });
  tone(a, { at: at + 0.09, len: 0.08, freq: 220, freqTo: 120, gain: 0.05 });
}

/** The wax seal pressed on: a soft thump (an iron stamp in the fantasy theme). */
export function seal(at = 0) {
  const a = ac(); if (!a) return;
  tone(a, { at, len: 0.22, freq: heavy() ? 120 : 160, freqTo: 48, gain: 0.22 });
  noise(a, { at, len: 0.12, type: 'lowpass', freq: 900, gain: 0.09, attack: 0.004 });
  if (heavy()) {
    // the ring of an iron seal on a hard desk
    tone(a, { at, len: 0.7, freq: 523, gain: 0.03, type: 'triangle' });
    tone(a, { at, len: 0.5, freq: 1310, gain: 0.015, type: 'sine' });
  }
}

/** Wing beats: quick and light for a robin, slower and heavier for an eagle or a dragon. */
export function wings(courier = 'robin', at = 0) {
  const a = ac(); if (!a) return;
  const beats = { robin: [6, 0.07, 1800, 0.035], eagle: [4, 0.16, 700, 0.06], dragon: [3, 0.26, 260, 0.11] }[courier] || [6, 0.07, 1800, 0.035];
  const [n, gap, freq, gain] = beats;
  for (let i = 0; i < n; i++) {
    noise(a, { at: at + i * gap, len: gap * 0.9, type: 'lowpass', freq, freqTo: freq * 0.5, q: 1.2, gain, attack: gap * 0.3 });
  }
}

/** Something sweeping away: filing a letter, the courier leaving. */
export function whoosh(at = 0) {
  const a = ac(); if (!a) return;
  noise(a, { at, len: 0.42, freq: 380, freqTo: 1900, q: 1.1, gain: 0.07, attack: 0.16 });
}

/** Crumpling paper into the bin. */
export function crumple(at = 0) {
  const a = ac(); if (!a) return;
  for (let i = 0; i < 7; i++) {
    noise(a, { at: at + i * 0.035 + Math.random() * 0.02, len: 0.05 + Math.random() * 0.04, freq: 1500 + Math.random() * 2500, q: 1.5, gain: 0.05, attack: 0.004 });
  }
}

/** A seal cracking open: unlocking the mailbox. */
export function crack(at = 0) {
  const a = ac(); if (!a) return;
  noise(a, { at, len: 0.07, type: 'highpass', freq: 1800, gain: 0.1, attack: 0.002 });
  tone(a, { at, len: 0.12, freq: 300, freqTo: 90, gain: 0.08 });
  paper(at + 0.08);
}

/** A tiny tick for picking something in Settings, or a star. */
export function tick(at = 0) {
  const a = ac(); if (!a) return;
  tone(a, { at, len: 0.05, freq: heavy() ? 900 : 1500, freqTo: heavy() ? 500 : 900, gain: 0.04 });
}

/** The courier's call as it takes the letter. */
export function call(courier = 'robin', at = 0) {
  const a = ac(); if (!a) return;
  if (courier === 'dragon') {
    // a short growl
    const t = a.currentTime + 0.01 + at;
    const lp = a.createBiquadFilter(); lp.type = 'lowpass'; lp.frequency.value = 420; lp.Q.value = 3;
    const g = a.createGain();
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(0.08, t + 0.12);
    g.gain.exponentialRampToValueAtTime(0.0001, t + 0.7);
    lp.connect(g).connect(a.destination);
    const rough = a.createOscillator(); const rg = a.createGain();
    rough.frequency.value = 29; rg.gain.value = 16; rough.connect(rg);
    for (const f0 of [88, 93]) {
      const o = a.createOscillator(); o.type = 'sawtooth';
      o.frequency.setValueAtTime(f0, t); o.frequency.exponentialRampToValueAtTime(f0 * 0.7, t + 0.7);
      rg.connect(o.frequency); o.connect(lp); o.start(t); o.stop(t + 0.75);
    }
    rough.start(t); rough.stop(t + 0.75);
  } else if (courier === 'eagle') {
    tone(a, { at, len: 0.3, freq: 2700, freqTo: 1900, type: 'sawtooth', gain: 0.018 });
  } else {
    tone(a, { at, len: 0.08, freq: 3400, freqTo: 4400, gain: 0.03 });
    tone(a, { at: at + 0.1, len: 0.09, freq: 3700, freqTo: 4800, gain: 0.03 });
  }
}
