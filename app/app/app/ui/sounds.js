// Sounds: short built-in tones (made with WebAudio, so there are no files to ship) and own files
// from the settings folder. Events: click, launch, ready, crash.
const SOUND_EVENTS = ['click', 'launch', 'ready', 'crash'];

// One note: t = start (s), f = frequency, to = end frequency (glide), d = length, g = volume
const SOUND_PRESETS = {
  tick: [{ f: 1800, d: 0.03, type: 'square', g: 0.16 }],
  pop: [{ f: 520, to: 180, d: 0.09, type: 'sine', g: 0.4 }],
  chime: [{ f: 880, d: 0.35, type: 'sine', g: 0.3 }, { t: 0.09, f: 1320, d: 0.45, type: 'sine', g: 0.25 }],
  ding: [{ f: 1568, d: 0.6, type: 'triangle', g: 0.3 }],
  sweep: [{ f: 200, to: 1400, d: 0.25, type: 'sawtooth', g: 0.12 }],
  fanfare: [
    { f: 523, d: 0.14, type: 'triangle', g: 0.3 }, { t: 0.12, f: 659, d: 0.14, type: 'triangle', g: 0.3 },
    { t: 0.24, f: 784, d: 0.14, type: 'triangle', g: 0.3 }, { t: 0.38, f: 1047, d: 0.5, type: 'triangle', g: 0.3 },
  ],
  low: [{ f: 196, d: 0.25, type: 'square', g: 0.18 }, { t: 0.18, f: 147, d: 0.4, type: 'square', g: 0.18 }],
};

let audioCtx = null;
const customSounds = new Map(); // stored file name -> data URL (or null when it could not be read)

function ensureAudio() {
  if (!audioCtx) {
    const Ctx = window.AudioContext || window.webkitAudioContext;
    if (!Ctx) return null;
    audioCtx = new Ctx();
  }
  if (audioCtx.state === 'suspended') audioCtx.resume().catch(() => {});
  return audioCtx;
}

function playPreset(name, volume) {
  const notes = SOUND_PRESETS[name];
  const ctx = notes && ensureAudio();
  if (!ctx) return;
  const now = ctx.currentTime;
  for (const n of notes) {
    const start = now + (n.t || 0);
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = n.type || 'sine';
    osc.frequency.setValueAtTime(n.f, start);
    if (n.to) osc.frequency.exponentialRampToValueAtTime(n.to, start + n.d);
    const peak = Math.max(0.0002, n.g * volume);
    gain.gain.setValueAtTime(0.0001, start);
    gain.gain.exponentialRampToValueAtTime(peak, start + 0.005);
    gain.gain.exponentialRampToValueAtTime(0.0001, start + n.d);
    osc.connect(gain).connect(ctx.destination);
    osc.start(start);
    osc.stop(start + n.d + 0.02);
  }
}

async function playCustomSound(file, volume) {
  if (!file) return;
  if (!customSounds.has(file)) {
    try { customSounds.set(file, await invoke('get_sound', { name: file })); } catch (e) { customSounds.set(file, null); }
  }
  const url = customSounds.get(file);
  if (!url) return;
  const a = new Audio(url);
  a.volume = volume;
  a.play().catch(() => {});
}

// `force` plays even when sounds are switched off (the test buttons in the settings).
function playSound(ev, force = false) {
  const s = S.data.sounds;
  if (!s || (!s.enabled && !force)) return;
  const slot = s[ev];
  if (!slot || slot.kind === 'none') return;
  const volume = Math.min(1, Math.max(0, Number.isFinite(+s.volume) ? +s.volume : 0.6));
  if (slot.kind === 'custom') playCustomSound(slot.file, volume);
  else playPreset(slot.kind, volume);
}

// Button clicks. The audio engine is started on the first click, because browsers only allow sound after one.
let lastClickSound = 0;
document.addEventListener('click', (e) => {
  const s = S.data && S.data.sounds;
  if (!s || !s.enabled || s.click.kind === 'none') return;
  const hit = e.target.closest && e.target.closest('button, .nav-btn, .m-chip, .theme-card, .item, .card, summary, select, .switch');
  if (!hit || hit.disabled || hit.dataset.nosound) return;
  const now = performance.now();
  if (now - lastClickSound < 60) return;
  lastClickSound = now;
  playSound('click');
}, true);

// A sound file that is replaced or removed must be read again.
function forgetCustomSounds() { customSounds.clear(); }
