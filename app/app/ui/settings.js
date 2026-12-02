// Central settings store (settings.json, written by the Rust side) and the theme engine.
// Nothing in here touches the DOM except applyAppearance() and friends at the bottom.

const SCHEMA_VERSION = 1;

// Mirror of the defaults in src/ui_settings.rs. The backend always returns a completed
// document; this copy is only the fallback when the backend cannot be reached, and the
// source for "reset to defaults".
const DEFAULT_SETTINGS = {
  schemaVersion: SCHEMA_VERSION,
  appearance: {
    theme: 'nyx-violet', followSystem: false, accent: null,
    background: { type: 'none', value: '', gradient: { from: '#2a1458', to: '#0d0b14', angle: 135 }, blur: 12, panelOpacity: 0.85, instanceBanner: true },
    radius: 12, density: 'comfortable', fontFamily: 'system', customFont: '', fontSize: 14, uiScale: 1.0, animations: true, buttonStyle: '3d',
    customCss: '', customCssEnabled: false, shadow: 'none', borderWidth: 1, glassBlur: 10, gradients: 0,
    playButton: { style: 'solid', size: 'normal' },
    schedule: { enabled: false, dayTheme: 'light', nightTheme: 'nyx-violet', from: '07:00', to: '19:00' },
  },
  library: { view: 'cards', cardSize: 220, cardFields: ['playtime', 'loader', 'version'], sortBy: 'lastPlayed', favoritesFirst: true, groups: [], order: [], tagFilter: '', showToolbar: false },
  sidebar: {
    items: [{ id: 'home', visible: true }, { id: 'instances', visible: true }, { id: 'discover', visible: true }, { id: 'skins', visible: true }, { id: 'stats', visible: true }, { id: 'servers', visible: true }, { id: 'settings', visible: true }],
    iconsOnly: true, position: 'left', pinnedInstances: [],
  },
  home: { sections: [{ id: 'recent', visible: true }, { id: 'updates', visible: true }, { id: 'packs', visible: true }, { id: 'favinst', visible: false }, { id: 'stats', visible: false }], recentCount: 5, startTab: 'home' },
  instancePage: { layout: 'modern', defaultTab: 'content', visibleTabs: ['content', 'worlds', 'screenshots', 'files', 'logs', 'options'], contentColumns: ['version'] },
  behavior: {
    onLaunch: 'keep', autoShowLogs: false, notifyOnExit: true, notifyOnCrash: true,
    updates: { checkOnStart: false, intervalHours: 0, autoUpdateMods: false, lastCheck: 0, launcherMode: 'manual', packHint: true, packSkip: {} },
    confirmDialogs: { delete: true, update: true },
  },
  sounds: { enabled: false, volume: 0.6, click: { kind: 'none', file: '' }, launch: { kind: 'none', file: '' }, ready: { kind: 'none', file: '' }, crash: { kind: 'none', file: '' } },
  inGame: { menuTheme: true, colors: { bg: '#0d0b14', accent: '#8b5cf6' } },
  favorites: { items: [], onCreate: 'ask' },
  instanceSync: {
    schema: 1, mode: 'shared', joined: [],
    source: '', sources: {}, categories: ['options_keys', 'options_video', 'options_sound', 'servers', 'resourcepacks'],
    targets: { mode: 'all', ids: [], group: '', tag: '' }, never: [],
    onCreate: 'ask', beforeLaunch: false, afterExit: 'off', reverse: false, serverList: 'merge',
  },
  search: { mode: 'infinite' },
  skins: { sort: 'added', collapsed: { your: false, defaults: false, capes: false, customCapes: false } },
  language: 'en',
  shortcuts: { quickSearch: 'Ctrl+K', goHome: '', goLibrary: '', goDiscover: '', goSettings: '', newInstance: '', checkUpdates: '', playLast: '', toggleHovered: '' },
  instances: {},
};

const clone = (x) => JSON.parse(JSON.stringify(x));
const S = { data: clone(DEFAULT_SETTINGS), readOnly: false, loaded: false, notice: null };
const cfg = () => S.data;

function getPath(path, obj = S.data) {
  return path.split('.').reduce((o, k) => (o == null ? undefined : o[k]), obj);
}

function setPath(path, value, obj = S.data) {
  const keys = path.split('.');
  const last = keys.pop();
  let o = obj;
  for (const k of keys) {
    if (typeof o[k] !== 'object' || o[k] === null) o[k] = {};
    o = o[k];
  }
  o[last] = value;
}

let saveTimer = null;
let saveChain = Promise.resolve();

function saveSettingsSoon() {
  if (S.readOnly) return;
  clearTimeout(saveTimer);
  saveTimer = setTimeout(flushSettings, 250);
}

// Writes are chained so two quick saves cannot arrive out of order.
function flushSettings() {
  clearTimeout(saveTimer);
  if (S.readOnly) return saveChain;
  const snapshot = clone(S.data);
  saveChain = saveChain.then(() => invoke('save_ui_settings', { settings: snapshot })).catch((e) => setStatus(String(e), true));
  return saveChain;
}

function setCfg(path, value) {
  setPath(path, value);
  saveSettingsSoon();
}

// Per-instance extras (favorite, group, tags, accent, launch options) live under instances.<id>.
function instMeta(id) {
  if (!S.data.instances || typeof S.data.instances !== 'object') S.data.instances = {};
  return S.data.instances[id] || (S.data.instances[id] = {});
}
const peekMeta = (id) => (S.data.instances && S.data.instances[id]) || {};

async function loadSettings() {
  let res;
  try {
    res = await invoke('load_ui_settings');
  } catch (e) {
    S.readOnly = true;
    S.notice = String(e);
    return;
  }
  S.data = res.settings;
  S.readOnly = !!res.readOnly;
  S.notice = res.notice || null;
  S.loaded = true;
  S.firstRun = !res.existed;

  // One-time move from the browser storage into settings.json
  try {
    const accent = localStorage.getItem('accent');
    const layout = localStorage.getItem('layout');
    if (!res.existed && !S.readOnly) {
      if (accent && /^#[0-9a-f]{6}$/i.test(accent)) S.data.appearance.accent = accent.toLowerCase();
      if (layout === 'classic' || layout === 'modern') S.data.instancePage.layout = layout;
      await flushSettings();
    }
    if (!S.readOnly) { localStorage.removeItem('accent'); localStorage.removeItem('layout'); }
  } catch (e) { /* storage not available, nothing to migrate */ }
}

// ---------------------------------------------------------------------------------------------
// colour helpers
// ---------------------------------------------------------------------------------------------
function hexToHsl(hex) {
  const r = parseInt(hex.slice(1, 3), 16) / 255, g = parseInt(hex.slice(3, 5), 16) / 255, b = parseInt(hex.slice(5, 7), 16) / 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b);
  let h = 0, s = 0;
  const l = (max + min) / 2;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
    else if (max === g) h = (b - r) / d + 2;
    else h = (r - g) / d + 4;
    h *= 60;
  }
  return [h, s * 100, l * 100];
}

function hslToHex(h, s, l) {
  s /= 100; l /= 100;
  const k = (n) => (n + h / 30) % 12;
  const a = s * Math.min(l, 1 - l);
  const f = (n) => Math.round(255 * (l - a * Math.max(-1, Math.min(k(n) - 3, Math.min(9 - k(n), 1)))));
  return '#' + [f(0), f(8), f(4)].map((v) => v.toString(16).padStart(2, '0')).join('');
}

function expandHex(c) {
  return /^#[0-9a-f]{3}$/i.test(c) ? '#' + [...c.slice(1)].map((x) => x + x).join('') : c;
}

// The four variables that make up an accent colour
function accentVars(hex) {
  hex = expandHex(hex);
  const [h, s, l] = hexToHsl(hex);
  const lum = (0.299 * parseInt(hex.slice(1, 3), 16) + 0.587 * parseInt(hex.slice(3, 5), 16) + 0.114 * parseInt(hex.slice(5, 7), 16)) / 255;
  return {
    '--accent': hex,
    '--accent2': hslToHex(h, s, Math.min(l + 12, 85)),
    '--accent-dark': hslToHex(h, s, Math.max(l - 18, 8)),
    '--on-accent': lum > 0.6 ? '#000' : '#fff',
  };
}
const accentStyle = (hex) => Object.entries(accentVars(hex)).map(([k, v]) => `${k}:${v}`).join(';');

// ---------------------------------------------------------------------------------------------
// themes
// ---------------------------------------------------------------------------------------------
const BUILTIN_THEMES = [
  { id: 'nyx-violet', name: 'Nyx Violet', base: 'dark', radius: 12, density: 'comfortable', font: 'system',
    colors: { bg: '#0d0b14', panel: '#15121f', card: '#1b1729', line: '#2a2540', text: '#e8e6f2', dim: '#8c88a6', accent: '#8b5cf6', danger: '#ef4444' } },
  { id: 'midnight', name: 'Midnight', base: 'dark', radius: 12, density: 'comfortable', font: 'system',
    colors: { bg: '#0a0f1e', panel: '#0f1830', card: '#15203f', line: '#243157', text: '#e4eaff', dim: '#8793b8', accent: '#3b82f6', danger: '#ef4444' } },
  { id: 'amoled', name: 'AMOLED Black', base: 'dark', radius: 12, density: 'comfortable', font: 'system',
    colors: { bg: '#000000', panel: '#050505', card: '#0d0d0d', line: '#1f1f1f', text: '#f2f2f2', dim: '#8a8a8a', accent: '#8b5cf6', danger: '#ef4444' } },
  { id: 'light', name: 'Light', base: 'light', radius: 12, density: 'comfortable', font: 'system',
    colors: { bg: '#f3f2f8', panel: '#ffffff', card: '#ebe9f4', line: '#d5d1e6', text: '#1c1a29', dim: '#66637f', accent: '#7c3aed', danger: '#dc2626' } },
];
const SYSTEM_THEME = { id: 'system', name: 'System' };

const THEMES = { custom: [] }; // custom themes from the theme folder
const allThemes = () => [...BUILTIN_THEMES, ...THEMES.custom];
const findTheme = (id) => allThemes().find((t) => t.id === id);

const FONT_STACKS = {
  system: '"Segoe UI", system-ui, sans-serif',
  sans: 'Inter, "Helvetica Neue", Arial, sans-serif',
  serif: 'Georgia, "Times New Roman", serif',
  mono: 'Consolas, "SF Mono", "DejaVu Sans Mono", monospace',
  rounded: 'Nunito, "Varela Round", "SF Pro Rounded", system-ui, sans-serif',
};
const DENSITY = { compact: 0.78, comfortable: 1, spacious: 1.25 };

async function loadThemes() {
  try { THEMES.custom = await invoke('list_themes'); } catch (e) { THEMES.custom = []; }
}

const systemDark = () => !window.matchMedia || window.matchMedia('(prefers-color-scheme: dark)').matches;

// The theme that is actually shown right now
function minutesOf(hhmm, fallback) {
  const m = /^(\d\d):(\d\d)$/.exec(hhmm || '');
  return m ? (+m[1]) * 60 + (+m[2]) : fallback;
}

// True between "day starts" and "night starts" (the range may wrap past midnight).
function isDayNow(sch) {
  const from = minutesOf(sch.from, 420), to = minutesOf(sch.to, 1140);
  const d = new Date();
  const now = d.getHours() * 60 + d.getMinutes();
  return from <= to ? now >= from && now < to : now >= from || now < to;
}

function activeTheme() {
  const a = S.data.appearance;
  const sch = a.schedule;
  if (sch && sch.enabled) {
    const id = isDayNow(sch) ? sch.dayTheme : sch.nightTheme;
    if (id === 'system') return findTheme(systemDark() ? 'nyx-violet' : 'light');
    const th = findTheme(id);
    if (th) return th;
  }
  if (a.followSystem || a.theme === 'system') return findTheme(systemDark() ? 'nyx-violet' : 'light');
  return findTheme(a.theme) || BUILTIN_THEMES[0];
}

function setVars(vars, el = document.documentElement) {
  for (const [k, v] of Object.entries(vars)) el.style.setProperty(k, v);
}

// Applies one theme object. `a` (appearance settings) can override accent, radius, density and font.
function applyTheme(theme, a = S.data.appearance) {
  const c = theme.colors;
  const accent = a.accent && /^#[0-9a-f]{6}$/i.test(a.accent) ? a.accent : c.accent;
  setVars({
    '--bg': c.bg, '--panel': c.panel, '--card': c.card, '--line': c.line, '--text': c.text, '--dim': c.dim, '--danger': c.danger,
    ...accentVars(accent),
  });
  document.documentElement.style.colorScheme = theme.base === 'light' ? 'light' : 'dark';
  document.documentElement.dataset.theme = theme.id;
}

function fontStack(a) {
  if (a.fontFamily === 'custom') {
    const name = String(a.customFont || '').replace(/[^\p{L}\p{N} _-]/gu, '').trim();
    return name ? `"${name}", ${FONT_STACKS.system}` : FONT_STACKS.system;
  }
  return FONT_STACKS[a.fontFamily] || FONT_STACKS.system;
}

// Radius, density, font, size, buttons, animations, background and window zoom
function applyAppearance() {
  const a = S.data.appearance;
  const theme = activeTheme();
  applyTheme(theme, a);

  // Radius, density and font come from the settings. Choosing a custom theme copies its own values there.
  const radius = Number.isFinite(+a.radius) ? Math.min(28, Math.max(0, +a.radius)) : 12;
  const density = DENSITY[a.density] ?? 1;
  const fs = Math.min(22, Math.max(11, +a.fontSize || 14));
  setVars({
    '--rs': String(radius / 12),
    '--d': String(density),
    '--fs': fs + 'px',
    '--fz': String(fs / 14),
    '--font': fontStack(a),
  });
  syncInGameColors(theme, a);
  setVars(effectVars(a));
  applyPlayButton(a);
  applySidebarPosition();
  applyCustomCss();
  document.body.classList.toggle('flat', a.buttonStyle === 'flat');
  document.body.classList.toggle('no-anim', !a.animations);
  applyBackground();
  applyZoom();
}

// Shadows, border width, gradients. `fx` is the appearance object or the `effects` of a theme.
const SHADOWS = { none: 'none', soft: '0 2px 10px rgba(0,0,0,.28)', strong: '0 8px 26px rgba(0,0,0,.5)' };
const clampNum = (v, min, max, def) => (Number.isFinite(+v) ? Math.min(max, Math.max(min, +v)) : def);

function effectVars(fx) {
  const g = clampNum(fx.gradients, 0, 100, 0);
  return {
    '--bw': clampNum(fx.borderWidth, 0, 3, 1) + 'px',
    '--card-shadow': SHADOWS[fx.shadow] || 'none',
    '--grad-a': (g * 0.22).toFixed(1) + '%',
    '--grad-btn': (g * 0.4).toFixed(1) + '%',
  };
}

function applyPlayButton(a) {
  const pb = a.playButton || {};
  for (const x of ['solid', 'gradient', 'outline', 'pill']) document.body.classList.toggle('pb-' + x, pb.style === x);
  for (const x of ['small', 'large']) document.body.classList.toggle('pbs-' + x, pb.size === x);
}

function applySidebarPosition() {
  const pos = S.data.sidebar && S.data.sidebar.position;
  document.body.dataset.nav = ['right', 'top', 'bottom'].includes(pos) ? pos : 'left';
}

// Remote URLs and @import are cut out, so a shared settings backup cannot make the launcher load anything from the web.
function sanitizeCss(css) {
  return String(css || '').slice(0, 100000)
    .replace(/@import[^;{]*;?/gi, '/* @import blocked */')
    .replace(/url\(\s*(['"]?)\s*(?:https?:)?\/\//gi, 'url($1about:blank#');
}

function applyCustomCss() {
  let n = document.getElementById('userCss');
  if (!n) { n = document.createElement('style'); n.id = 'userCss'; document.head.append(n); }
  const a = S.data.appearance;
  n.textContent = a.customCssEnabled ? sanitizeCss(a.customCss) : '';
}

// The in-game menu theme is built by the backend from these colours (the theme files live here in the page).
function syncInGameColors(theme, a) {
  if (!S.data.inGame || typeof S.data.inGame !== 'object') S.data.inGame = clone(DEFAULT_SETTINGS.inGame);
  if (!S.data.inGame.colors) S.data.inGame.colors = clone(DEFAULT_SETTINGS.inGame.colors);
  const accent = expandHex(a.accent && /^#[0-9a-f]{6}$/i.test(a.accent) ? a.accent : theme.colors.accent).toLowerCase();
  const bg = expandHex(theme.colors.bg).toLowerCase();
  const cur = S.data.inGame.colors;
  if (cur.bg !== bg || cur.accent !== accent) { cur.bg = bg; cur.accent = accent; saveSettingsSoon(); }
}

let bgCache = { name: null, url: null };

async function applyBackground() {
  const b0 = S.data.appearance;
  const b = b0.background;
  const fx = document.getElementById('bgfx');
  let css = '';
  if (b.type === 'image' && b.value) {
    if (bgCache.name !== b.value) {
      bgCache = { name: b.value, url: null };
      try { bgCache.url = await invoke('get_background', { name: b.value }); } catch (e) { bgCache.url = null; }
    }
    if (bgCache.url) css = `center / cover no-repeat url("${bgCache.url}")`;
  } else if (b.type === 'gradient') {
    const g = b.gradient || {};
    css = `linear-gradient(${+g.angle || 0}deg, ${g.from || '#000'}, ${g.to || '#000'})`;
  }
  const on = !!css;
  document.body.classList.toggle('has-bg', on);
  const blur = on && b.type === 'image' ? Math.max(0, +b.blur || 0) : 0;
  fx.style.background = css;
  fx.style.filter = blur ? `blur(${blur}px)` : '';
  fx.style.transform = blur ? 'scale(1.08)' : '';
  const opacity = Math.min(1, Math.max(0.2, +b.panelOpacity || 1));
  const glass = Math.min(30, Math.max(0, Number.isFinite(+b0.glassBlur) ? +b0.glassBlur : 10));
  setVars({ '--surface-a': on ? Math.round(opacity * 100) + '%' : '100%', '--glass': on ? glass + 'px' : '0px' });
}

async function applyZoom() {
  const scale = Math.min(1.6, Math.max(0.7, +S.data.appearance.uiScale || 1));
  try {
    await window.__TAURI__.webview.getCurrentWebview().setZoom(scale);
    document.documentElement.style.zoom = '';
  } catch (e) {
    document.documentElement.style.zoom = scale === 1 ? '' : String(scale);
  }
}

if (window.matchMedia) {
  window.matchMedia('(prefers-color-scheme: dark)').addEventListener?.('change', () => {
    if (S.data.appearance.followSystem || S.data.appearance.theme === 'system') applyAppearance();
  });
}

// With a schedule the theme has to change by itself when the time of day passes the limit.
setInterval(() => {
  const sch = S.data.appearance.schedule;
  if (!sch || !sch.enabled) return;
  const dlg = document.getElementById('themeDialog');
  if (dlg && dlg.open) return;
  if (activeTheme().id !== document.documentElement.dataset.theme) applyAppearance();
}, 30000);

function slugify(name) {
  const base = String(name).toLowerCase().normalize('NFKD').replace(/[\u0300-\u036f]/g, '').replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 36);
  return base || 'theme';
}

function uniqueThemeId(name) {
  const base = slugify(name);
  let id = base, n = 2;
  while (findTheme(id) || id === 'system') id = `${base}-${n++}`;
  return id;
}
