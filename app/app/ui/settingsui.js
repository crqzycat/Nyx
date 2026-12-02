// The settings pages. Every control reads and writes one path in settings.json.

const SET_TABS = [['account', 'Account'], ['general', 'General'], ['layout', 'Interface'], ['library', 'Library'], ['behavior', 'Behavior'], ['shortcuts', 'Shortcuts'], ['appearance', 'Appearance'], ['favorites', 'Favorites'], ['sync', 'Instance sync'], ['backup', 'Backup']];
// Sidebar groups, so the nine pages are not one long row.
const SET_GROUPS = [['Personal', ['account']], ['App', ['general', 'layout', 'library', 'behavior', 'shortcuts']], ['Look', ['appearance']], ['Content', ['favorites', 'sync']], ['Data', ['backup']]];
const SET_ICONS = { account: '👤', general: '⚙️', layout: '🧩', library: '📚', behavior: '🎮', shortcuts: '⌨️', appearance: '🎨', favorites: '⭐', sync: '🔄', backup: '💾' };
const SET_INFO = {
  account: 'Sign in and manage your Minecraft accounts.',
  general: 'Memory, Java and login defaults for new instances.',
  layout: 'Language, sidebar and home page.',
  library: 'How instances and search results are shown.',
  behavior: 'What happens when the game starts, updates and confirmations.',
  shortcuts: 'Keyboard shortcuts for quick actions.',
  appearance: 'Themes, colors, background and fonts.',
  favorites: 'Mods you want in every new instance.',
  sync: 'Keep settings the same in all your instances.',
  backup: 'Export, import and reset your settings.',
};
// Extra search words (English + German) per page and per panel, so "ram", "dark" or "sprache" find the right place.
const SET_TAB_KW = {
  account: 'konto', general: 'allgemein', layout: 'oberflaeche interface', library: 'bibliothek', behavior: 'verhalten',
  shortcuts: 'kuerzel tastatur', appearance: 'aussehen design', favorites: 'favoriten', sync: 'synchronisieren abgleich übernehmen kopieren instanz', backup: 'sicherung',
};
const SET_PANEL_KW = {
  'Accounts': 'login microsoft konto anmelden', 'Offline account': 'cracked name spielername',
  'New instances': 'ram memory speicher arbeitsspeicher xmx xms mb', 'Java': 'jvm jdk runtime laufzeit', 'Advanced': 'azure client id login erweitert',
  'Theme': 'design dunkel hell dark light system', 'Accent color': 'farbe akzent color', 'Background': 'hintergrund wallpaper bild blur gradient verlauf',
  'Fine tuning': 'schrift schriftart font größe zoom scale skalierung radius ecken dichte animationen',
  'Scheduled theme': 'zeitplan automatisch tag nacht hell dunkel uhrzeit zeit',
  'Effects': 'schatten rahmen glas blur verlauf gradient border shadow',
  'Play button': 'spielen button knopf stil größe pille',
  'Custom CSS': 'css stylesheet eigenes design code',
  'Sounds': 'ton klang geräusche lautstärke audio klick musik',
  'Language': 'sprache deutsch english', 'Sidebar': 'seitenleiste navigation menü icons', 'Home': 'start startseite',
  'Search results': 'suche scrollen seiten discover', 'Library': 'bibliothek instanzen sortierung gruppen ansicht',
  'Instance page': 'instanz seite tabs layout', 'Game start': 'spielstart minimieren verstecken logs absturz crash',
  'In the game': 'menü titelbildschirm minecraft', 'Updates': 'aktualisieren automatisch intervall', 'Confirmations': 'bestätigen fragen löschen',
  'Keyboard shortcuts': 'kürzel tastatur hotkeys', 'Backup': 'sicherung export import', 'Reset': 'zurücksetzen standard',
  'When you create an instance': 'favoriten neue instanz',
  'Source instance': 'quelle hauptinstanz vorlage synchronisieren', 'What is synced': 'optionen einstellungen server resourcepacks shader config',
  'When it is synced': 'automatisch neue instanz start',
};
let settingsTab = 'account';
let settingsSearching = false;

function buildSettingsTabs() {
  if ($('#setTabs').children.length) return;
  const kids = [];
  for (const [group, ids] of SET_GROUPS) {
    kids.push(el('div', { className: 'set-grp', textContent: group }));
    for (const id of ids) {
      const label = SET_TABS.find(([i]) => i === id)[1];
      const b = el('button', { className: 'stab', onclick: () => showSettingsTab(id) },
        el('span', { className: 'ico', textContent: SET_ICONS[id] }), el('span', { textContent: label }));
      b.dataset.set = id;
      kids.push(b);
    }
  }
  $('#setTabs').replaceChildren(...kids);
}

function onSettingsShown() {
  buildSettingsTabs();
  initSettingsSearch();
  if (settingsSearching) { applySettingsFilter(); return; }
  showSettingsTab(settingsTab);
}

// Fills one page. Favorites is skipped while searching because it starts a Modrinth query.
function buildSettingsTab(name) {
  const build = { appearance: buildAppearance, layout: buildInterface, library: buildLibrarySettings, favorites: buildFavorites, sync: buildSync, behavior: buildBehavior, shortcuts: buildShortcuts, backup: buildBackup }[name];
  if (build) build($('#set-' + name));
  if (name === 'general') loadGeneral();
  if (name === 'account') showAccount();
}

function showSettingsTab(name) {
  buildSettingsTabs();
  initSettingsSearch();
  if (settingsSearching) clearSettingsSearch(true);
  settingsTab = name;
  document.querySelectorAll('#setTabs .stab').forEach((b) => b.classList.toggle('active', b.dataset.set === name));
  for (const [id] of SET_TABS) $('#set-' + id).style.display = id === name ? 'block' : 'none';
  $('#setHead').style.display = '';
  $('#setHeadTitle').textContent = tr(SET_TABS.find(([i]) => i === name)[1]);
  $('#setHeadText').textContent = tr(SET_INFO[name]);
  buildSettingsTab(name);
}

// ---------- settings search ----------
const normQ = (s) => String(s || '').toLowerCase().normalize('NFD').replace(/[\u0300-\u036f]/g, '');
let setSearchTimer = null, filterQueued = false, searchInited = false;

function initSettingsSearch() {
  if (searchInited) return;
  searchInited = true;
  const input = $('#setSearch');
  input.addEventListener('input', () => { clearTimeout(setSearchTimer); setSearchTimer = setTimeout(runSettingsSearch, 80); });
  input.addEventListener('keydown', (e) => { if (e.key === 'Escape' && input.value) { e.preventDefault(); e.stopPropagation(); clearSettingsSearch(); } });
  // Ctrl+F in the settings jumps to the search field.
  document.addEventListener('keydown', (e) => {
    if (currentTab === 'settings' && (e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'f') { e.preventDefault(); input.focus(); input.select(); }
  });
  // Pages rebuild themselves after some changes (language, theme list...). Keep the filter on them.
  new MutationObserver(() => {
    if (!settingsSearching || filterQueued) return;
    filterQueued = true;
    requestAnimationFrame(() => { filterQueued = false; if (settingsSearching) applySettingsFilter(); });
  }).observe($('#setMain'), { childList: true, subtree: true });
}

function runSettingsSearch() {
  const q = $('#setSearch').value.trim();
  if (!q) { clearSettingsSearch(); return; }
  if (!settingsSearching) {
    settingsSearching = true;
    $('#tab-settings').classList.add('searching');
    document.querySelectorAll('#setTabs .stab').forEach((b) => b.classList.remove('active'));
    $('#setHead').style.display = 'none';
    for (const [id] of SET_TABS) {
      if (id === 'favorites') {
        const box = $('#set-favorites');
        FAV.feed && FAV.feed.io && FAV.feed.io.disconnect();
        box.replaceChildren(panel('When you create an instance', selCtl('Your favorites', 'favorites.onCreate', FAV_MODES.map(([v, l]) => [v, tr(l)]), null, 'Favorites are added right after the instance is created. Only those that exist for its Minecraft version and loader are installed.')));
      } else buildSettingsTab(id);
    }
  }
  applySettingsFilter();
}

function applySettingsFilter() {
  const words = normQ($('#setSearch').value).split(/\s+/).filter(Boolean);
  if (!words.length) return;
  const all = (hay) => words.every((w) => hay.includes(w));
  let hits = 0;
  for (const [id, label] of SET_TABS) {
    const box = $('#set-' + id);
    box.dataset.title = tr(label);
    box.querySelectorAll('.sf-hide, .sf-hit').forEach((n) => n.classList.remove('sf-hide', 'sf-hit'));
    const tabFull = all(normQ(tr(label) + ' ' + label + ' ' + SET_TAB_KW[id]));
    let tabHits = 0;
    const others = [];
    for (const child of box.children) {
      if (!child.classList.contains('panel')) { others.push(child); continue; }
      const key = child.dataset.k || '';
      const title = child.querySelector('h3') ? child.querySelector('h3').textContent : '';
      const full = tabFull || all(normQ(title + ' ' + key + ' ' + (SET_PANEL_KW[key] || '')));
      let shown = 0;
      for (const item of child.children) {
        if (item.tagName === 'H3') continue;
        const ok = full || all(normQ(item.textContent));
        item.classList.toggle('sf-hide', !ok);
        if (ok) { shown++; if (!full) item.classList.add('sf-hit'); }
      }
      child.classList.toggle('sf-hide', !full && !shown);
      if (full || shown) tabHits += Math.max(shown, 1);
    }
    // loose elements such as the Save button of General only belong to a page that has hits
    others.forEach((n) => n.classList.toggle('sf-hide', !tabHits));
    box.style.display = tabHits ? 'block' : 'none';
    hits += tabHits;
  }
  $('#setNoResult').style.display = hits ? 'none' : 'flex';
  const c = $('#setCount');
  c.style.display = hits ? '' : 'none';
  c.textContent = t('{0} results for "{1}"', [hits, $('#setSearch').value.trim()]);
}

function clearSettingsSearch(keepTab) {
  clearTimeout(setSearchTimer);
  $('#setSearch').value = '';
  settingsSearching = false;
  $('#tab-settings').classList.remove('searching');
  $('#setNoResult').style.display = 'none';
  $('#setCount').style.display = 'none';
  for (const [id] of SET_TABS) {
    const box = $('#set-' + id);
    box.querySelectorAll('.sf-hide, .sf-hit').forEach((n) => n.classList.remove('sf-hide', 'sf-hit'));
    delete box.dataset.title;
  }
  if (!keepTab) showSettingsTab(settingsTab);
}

// ---------- control helpers ----------
const panel = (title, ...kids) => { const p = el('div', { className: 'panel' }, el('h3', { textContent: title }), ...kids); p.dataset.k = title; return p; };
const ctl = (label, input, hint) => el('div', { className: 'ctl' }, el('div', { className: 'l' }, el('span', { textContent: label }), ...(hint ? [el('small', { textContent: hint })] : [])), input);

function sw(path, after) {
  return el('label', { className: 'switch' },
    el('input', { type: 'checkbox', checked: !!getPath(path), onchange: (e) => { setCfg(path, e.target.checked); after && after(e.target.checked); } }),
    el('span', { className: 'slider' }));
}
const swCtl = (label, path, after, hint) => ctl(label, sw(path, after), hint);

function selCtl(label, path, options, after, hint) {
  const s = el('select', { onchange: (e) => { setCfg(path, e.target.value); after && after(e.target.value); } },
    ...options.map(([v, l]) => el('option', { value: v, textContent: l })));
  s.value = String(getPath(path));
  return ctl(label, s, hint);
}

// Range with a live value. `live` = apply while dragging, otherwise when released.
function rangeCtl(label, path, { min, max, step = 1, fmt = (v) => v, live = true }, after) {
  const out = el('span', { textContent: fmt(getPath(path)) });
  const input = el('input', { type: 'range', min, max, step, value: getPath(path) });
  input.oninput = () => { out.textContent = fmt(+input.value); if (live) { setCfg(path, +input.value); after && after(); } };
  if (!live) input.onchange = () => { setCfg(path, +input.value); after && after(); };
  return ctl(label, el('div', { className: 'range' }, input, out));
}

// Reorderable list with a visibility switch for each entry.
function orderList(path, ids, labelOf, { locked = [], after, off = [] } = {}) {
  const box = el('div', { className: 'orderlist' });
  const render = () => {
    const list = normalizeList(getPath(path), ids, off);
    setPath(path, list);
    box.replaceChildren(...list.map((e, k) => {
      const lock = locked.includes(e.id);
      const move = (d) => { const j = k + d; if (j < 0 || j >= list.length) return; [list[k], list[j]] = [list[j], list[k]]; setCfg(path, list); render(); after && after(); };
      return el('div', { className: 'orow' + (e.visible ? '' : ' off') },
        el('span', { className: 'grow', textContent: labelOf(e.id) }),
        el('button', { className: 'm-icon-btn', textContent: '▲', title: 'Move up', disabled: k === 0, onclick: () => move(-1) }),
        el('button', { className: 'm-icon-btn', textContent: '▼', title: 'Move down', disabled: k === list.length - 1, onclick: () => move(1) }),
        el('label', { className: 'switch', title: lock ? 'This entry always stays visible' : '' },
          el('input', { type: 'checkbox', checked: e.visible, disabled: lock, onchange: (ev) => { e.visible = ev.target.checked; setCfg(path, list); render(); after && after(); } }),
          el('span', { className: 'slider' })));
    }));
  };
  render();
  return box;
}

function checkGroup(path, options, after) {
  return el('div', { style: 'display:flex;gap:16px;flex-wrap:wrap' }, ...options.map(([v, l]) => el('label', { className: 'check' },
    el('input', { type: 'checkbox', checked: getPath(path).includes(v), onchange: (e) => {
      const cur = getPath(path).filter((x) => x !== v);
      if (e.target.checked) cur.push(v);
      setCfg(path, options.map(([o]) => o).filter((o) => cur.includes(o)));
      after && after();
    } }), el('span', { textContent: l }))));
}

// ---------- appearance ----------
function buildAppearance(box) {
  const a = () => S.data.appearance;
  const reapply = () => applyAppearance();
  const rebuild = () => buildAppearance(box);

  // themes
  const cards = el('div', { className: 'theme-cards five' });
  const selected = a().followSystem || a().theme === 'system' ? 'system' : a().theme;
  const swatch = (t) => {
    const s = el('div', { className: 'tc-sw' }, ...[t.colors.bg, t.colors.panel, t.colors.card, t.colors.accent].map((c) => { const i = el('i'); i.style.background = c; return i; }));
    return s;
  };
  const addCard = (th, custom) => {
    const sys = th.id === 'system';
    const c = el('div', { className: 'theme-card' + (selected === th.id ? ' active' : ''), tabIndex: 0, role: 'button', onclick: () => selectTheme(th.id) },
      sys ? el('div', { className: 'tc-sw' }, ...[['#0d0b14', '#15121f'], ['#f3f2f8', '#ffffff']].flat().map((col) => { const i = el('i'); i.style.background = col; return i; })) : swatch(th),
      el('strong', { textContent: th.name }),
      ...(custom ? [el('div', { className: 'tc-actions' },
        el('span', { textContent: 'Edit', onclick: (e) => { e.stopPropagation(); openThemeEditor(th); } }),
        el('span', { textContent: 'Export', onclick: (e) => { e.stopPropagation(); exportThemeFile(th); } }),
        el('span', { textContent: 'Delete', onclick: (e) => { e.stopPropagation(); deleteThemeFile(th); } }))] : []));
    cards.append(c);
  };
  BUILTIN_THEMES.forEach((th) => addCard(th, false));
  addCard(SYSTEM_THEME, false);
  THEMES.custom.forEach((th) => addCard(th, true));

  const swatches = el('div', { className: 'swatches' }, ...['#8b5cf6', '#3b82f6', '#06b6d4', '#22c55e', '#eab308', '#f97316', '#ef4444', '#ec4899'].map((c) => {
    const b = el('button', { className: 'sw' + (a().accent === c ? ' active' : ''), title: c, onclick: () => { setCfg('appearance.accent', c); reapply(); rebuild(); } });
    b.style.background = c;
    return b;
  }));
  const pick = el('input', { type: 'color', value: a().accent || activeTheme().colors.accent, oninput: (e) => { setCfg('appearance.accent', e.target.value); reapply(); } });

  const bg = () => a().background;
  const bgType = selCtl('Type', 'appearance.background.type', [['none', 'None'], ['image', 'Image'], ['gradient', 'Gradient']], () => { reapply(); rebuild(); });
  const bgPanel = panel('Background', bgType);
  if (bg().type === 'image') {
    bgPanel.append(
      ctl('Image', el('div', { className: 'o-icon-btns' },
        el('button', { textContent: bg().value ? 'Change image…' : 'Choose image…', onclick: chooseBackground }),
        ...(bg().value ? [el('button', { textContent: 'Remove', onclick: removeBackground })] : []))),
      rangeCtl('Blur', 'appearance.background.blur', { min: 0, max: 40, fmt: (v) => v + ' px' }, reapply));
    if (!bg().value) bgPanel.append(el('div', { className: 'note', textContent: 'The image is copied into the Nyx settings folder.' }));
  }
  if (bg().type === 'gradient') {
    const g = () => bg().gradient;
    const colorIn = (key) => el('input', { type: 'color', value: g()[key], oninput: (e) => { setCfg(`appearance.background.gradient.${key}`, e.target.value); reapply(); } });
    bgPanel.append(ctl('From', colorIn('from')), ctl('To', colorIn('to')),
      rangeCtl('Angle', 'appearance.background.gradient.angle', { min: 0, max: 360, step: 5, fmt: (v) => v + '°' }, reapply));
  }
  if (bg().type !== 'none') bgPanel.append(rangeCtl('Surface opacity (glass)', 'appearance.background.panelOpacity', { min: 0.3, max: 1, step: 0.05, fmt: (v) => Math.round(v * 100) + ' %' }, reapply));
  bgPanel.append(swCtl('Instance icon as banner', 'appearance.background.instanceBanner', () => { if (M.inst && currentTab === 'mdetail') decorateMHeader(M.inst); }, 'Shows the instance icon blurred behind the instance header.'));

  const customFont = el('input', { value: a().customFont, placeholder: 'Font name', oninput: (e) => { setCfg('appearance.customFont', e.target.value); reapply(); } });
  const fine = panel('Fine tuning',
    rangeCtl('Corner radius', 'appearance.radius', { min: 0, max: 28, fmt: (v) => v + ' px' }, reapply),
    selCtl('Density', 'appearance.density', [['compact', 'Compact'], ['comfortable', 'Comfortable'], ['spacious', 'Spacious']], reapply),
    selCtl('Font', 'appearance.fontFamily', [['system', 'System'], ['sans', 'Sans-serif'], ['serif', 'Serif'], ['mono', 'Monospace'], ['rounded', 'Rounded'], ['custom', 'Custom…']], () => { reapply(); rebuild(); }),
    ...(a().fontFamily === 'custom' ? [ctl('Font name', customFont, 'An installed font')] : []),
    rangeCtl('Font size', 'appearance.fontSize', { min: 11, max: 22, fmt: (v) => v + ' px' }, reapply),
    rangeCtl('UI scale', 'appearance.uiScale', { min: 0.8, max: 1.5, step: 0.05, fmt: (v) => Math.round(v * 100) + ' %', live: false }, reapply),
    swCtl('Animations', 'appearance.animations', reapply),
    selCtl('Buttons', 'appearance.buttonStyle', [['3d', '3D'], ['flat', 'Flat']], reapply));

  // theme by time of day
  const themeOpts = [...allThemes().map((th) => [th.id, th.name]), ['system', tr('System')]];
  const timeIn = (key) => el('input', { type: 'time', value: a().schedule[key], onchange: (e) => { if (/^\d\d:\d\d$/.test(e.target.value)) { setCfg(`appearance.schedule.${key}`, e.target.value); reapply(); } } });
  const schedPanel = panel('Scheduled theme',
    swCtl('Switch theme by time of day', 'appearance.schedule.enabled', () => { reapply(); rebuild(); }, 'Replaces the selected theme while it is on. Accent color and fine tuning stay as they are.'));
  if (a().schedule.enabled) {
    schedPanel.append(selCtl('Day theme', 'appearance.schedule.dayTheme', themeOpts, reapply), selCtl('Night theme', 'appearance.schedule.nightTheme', themeOpts, reapply),
      ctl('Day starts', timeIn('from')), ctl('Night starts', timeIn('to')));
  }

  const fxPanel = panel('Effects',
    selCtl('Shadows', 'appearance.shadow', [['none', 'None'], ['soft', 'Soft'], ['strong', 'Strong']], reapply),
    rangeCtl('Border width', 'appearance.borderWidth', { min: 0, max: 3, fmt: (v) => v + ' px' }, reapply),
    rangeCtl('Gradients', 'appearance.gradients', { min: 0, max: 100, step: 5, fmt: (v) => v + ' %' }, reapply));
  if (bg().type !== 'none') fxPanel.append(rangeCtl('Glass blur', 'appearance.glassBlur', { min: 0, max: 30, fmt: (v) => v + ' px' }, reapply));

  const pbPanel = panel('Play button',
    selCtl('Style', 'appearance.playButton.style', [['solid', 'Solid'], ['gradient', 'Gradient'], ['outline', 'Outline'], ['pill', 'Pill']], reapply),
    selCtl('Size', 'appearance.playButton.size', [['small', 'Small'], ['normal', 'Normal'], ['large', 'Large']], reapply));

  const cssBox = el('textarea', { className: 'css-edit', rows: 10, spellcheck: false, value: a().customCss, placeholder: ':root { --accent: #22c55e; }\n.card { border-style: dashed; }' });
  let cssTimer = null;
  cssBox.oninput = () => { clearTimeout(cssTimer); cssTimer = setTimeout(() => { setCfg('appearance.customCss', cssBox.value.slice(0, 100000)); applyCustomCss(); }, 250); };
  const setCss = (text) => { cssBox.value = text; setCfg('appearance.customCss', text); applyCustomCss(); };
  const cssPanel = panel('Custom CSS',
    swCtl('Use custom CSS', 'appearance.customCssEnabled', reapply, 'Applied on top of everything else, live while you type. Remote URLs and @import are blocked.'),
    cssBox,
    el('div', { className: 'note', textContent: 'Variables: --bg --panel --card --line --text --dim --accent --danger' }),
    el('div', { className: 'o-icon-btns' },
      el('button', { textContent: 'Insert example', onclick: () => setCss('/* Example: green accent and dashed cards */\n:root { --accent: #22c55e; --accent2: #4ade80; --accent-dark: #15803d; }\n.card, .item { border-style: dashed; }\n') }),
      el('button', { textContent: 'Clear', onclick: () => setCss('') })));

  box.replaceChildren(
    panel('Theme', cards, el('div', { className: 'o-icon-btns' },
      el('button', { className: 'primary', textContent: 'New theme', onclick: () => openThemeEditor(null) }),
      el('button', { textContent: 'Import theme…', onclick: importThemeFile }))),
    panel('Accent color', swatches, ctl('Custom color', pick),
      el('div', {}, el('button', { textContent: 'Use theme color', onclick: () => { setCfg('appearance.accent', null); reapply(); rebuild(); } }))),
    schedPanel, bgPanel, fine, fxPanel, pbPanel, cssPanel);
}

function selectTheme(id) {
  const a = S.data.appearance;
  if (id === 'system') { a.theme = 'system'; a.followSystem = true; }
  else {
    a.theme = id;
    a.followSystem = false;
    const th = THEMES.custom.find((x) => x.id === id);
    if (th) {
      a.radius = th.radius; a.density = th.density; a.fontFamily = th.font;
      if (th.effects) Object.assign(a, { shadow: th.effects.shadow, borderWidth: th.effects.borderWidth, glassBlur: th.effects.glassBlur, gradients: th.effects.gradients });
    }
  }
  saveSettingsSoon();
  applyAppearance();
  buildAppearance($('#set-appearance'));
}

async function chooseBackground() {
  let path = null;
  try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Image', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try {
    const name = await invoke('import_background', { path });
    S.data.appearance.background.value = name;
    S.data.appearance.background.type = 'image';
    await flushSettings();
    invoke('prune_backgrounds', { keep: name }).catch(() => {});
    await applyBackground();
  } catch (e) { setStatus(String(e), true); }
  buildAppearance($('#set-appearance'));
}

async function removeBackground() {
  S.data.appearance.background.value = '';
  S.data.appearance.background.type = 'none';
  await flushSettings();
  invoke('prune_backgrounds', { keep: '' }).catch(() => {});
  applyAppearance();
  buildAppearance($('#set-appearance'));
}

// ---------- theme editor ----------
const COLOR_FIELDS = [['bg', 'Background'], ['panel', 'Panel'], ['card', 'Card'], ['line', 'Border'], ['text', 'Text'], ['dim', 'Muted text'], ['accent', 'Accent'], ['danger', 'Danger']];
let editing = null;

function themeFromEditor() {
  const colors = {};
  for (const [k] of COLOR_FIELDS) colors[k] = $('#te_' + k).value;
  return { ...editing.theme, name: $('#teName').value.trim() || 'My theme', base: $('#teBase').value, colors, radius: +$('#teRadius').value, density: $('#teDensity').value, font: $('#teFont').value,
    effects: { shadow: $('#teShadow').value, borderWidth: +$('#teBorder').value, glassBlur: +$('#teGlass').value, gradients: +$('#teGrad').value } };
}

function previewEditor() {
  const th = themeFromEditor();
  applyTheme(th, { ...S.data.appearance, accent: null });
  setVars({ '--rs': String(th.radius / 12), '--d': String(DENSITY[th.density] || 1), '--font': FONT_STACKS[th.font] || FONT_STACKS.system });
  setVars(effectVars(th.effects));
  if (document.body.classList.contains('has-bg')) setVars({ '--glass': clampNum(th.effects.glassBlur, 0, 30, 10) + 'px' });
}

function openThemeEditor(theme) {
  const base = theme || { ...clone(activeTheme()), id: null, name: '' };
  editing = { theme: { ...clone(base), id: theme ? theme.id : null }, isNew: !theme };
  $('#teName').value = theme ? theme.name : tr('My theme');
  $('#teBase').value = base.base;
  $('#teRadius').value = base.radius ?? S.data.appearance.radius;
  $('#teDensity').value = base.density || S.data.appearance.density;
  $('#teFont').replaceChildren(...Object.keys(FONT_STACKS).map((k) => el('option', { value: k, textContent: { system: 'System', sans: 'Sans-serif', serif: 'Serif', mono: 'Monospace', rounded: 'Rounded' }[k] })));
  $('#teFont').value = base.font || 'system';
  const a0 = S.data.appearance;
  const fx = base.effects || { shadow: a0.shadow, borderWidth: a0.borderWidth, glassBlur: a0.glassBlur, gradients: a0.gradients };
  $('#teShadow').value = fx.shadow || 'none';
  $('#teBorder').value = fx.borderWidth ?? 1;
  $('#teGlass').value = fx.glassBlur ?? 10;
  $('#teGrad').value = fx.gradients ?? 0;
  $('#teColors').replaceChildren(...COLOR_FIELDS.map(([k, label]) => el('label', { className: 'c' }, el('span', { textContent: label }),
    el('input', { type: 'color', id: 'te_' + k, value: expandHex(base.colors[k]), oninput: previewEditor }))));
  for (const id of ['#teBase', '#teRadius', '#teDensity', '#teFont', '#teShadow', '#teBorder', '#teGlass', '#teGrad']) $(id).oninput = previewEditor;
  previewEditor();
  $('#themeDialog').showModal();
}

function closeThemeEditor() {
  if ($('#themeDialog').open) $('#themeDialog').close();
  editing = null;
  applyAppearance();
}
$('#teCancel').onclick = closeThemeEditor;
$('#themeDialog').addEventListener('cancel', () => { editing = null; setTimeout(applyAppearance, 0); });

$('#teSave').onclick = async () => {
  const th = themeFromEditor();
  const out = { format: 'nyx-theme', version: 1, id: editing.theme.id || uniqueThemeId(th.name), name: th.name, base: th.base, colors: th.colors, radius: th.radius, density: th.density, font: th.font, effects: th.effects };
  try {
    const saved = await invoke('save_theme', { theme: out });
    await loadThemes();
    selectTheme(saved.id);
    setStatus(t('Theme "{0}" saved', [saved.name]));
  } catch (e) { setStatus(String(e), true); return; }
  $('#themeDialog').close();
  editing = null;
};

async function exportThemeFile(th) {
  let path = null;
  try { path = await window.__TAURI__.dialog.save({ defaultPath: `${th.id}.json`, filters: [{ name: 'Nyx theme', extensions: ['json'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try { await invoke('export_theme', { theme: { format: 'nyx-theme', version: 1, ...th }, path }); setStatus('Theme exported'); } catch (e) { setStatus(String(e), true); }
}

async function importThemeFile() {
  let path = null;
  try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Nyx theme', extensions: ['json'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try {
    const th = await invoke('import_theme', { path });
    await loadThemes();
    setStatus(t('Theme "{0}" imported', [th.name]));
    buildAppearance($('#set-appearance'));
  } catch (e) { setStatus(String(e), true); }
}

async function deleteThemeFile(th) {
  if (!(await confirmDialog(t('Delete theme "{0}"?', [th.name]), 'The theme file is deleted.', 'Delete', 'delete'))) return;
  try { await invoke('delete_theme', { id: th.id }); } catch (e) { setStatus(String(e), true); return; }
  await loadThemes();
  if (S.data.appearance.theme === th.id) { S.data.appearance.theme = 'nyx-violet'; saveSettingsSoon(); applyAppearance(); }
  buildAppearance($('#set-appearance'));
}

// ---------- interface ----------
function buildInterface(box) {
  const rebuildNav = () => buildNav();
  const lang = selCtl('Language', 'language', Object.entries(LANGS), (v) => { setLanguage(v); rerenderAll(); });
  const startTabs = [['home', 'Home'], ['instances', 'Library'], ['discover', 'Discover']];
  box.replaceChildren(
    panel('Language', lang),
    panel('Sidebar',
      swCtl('Icons only', 'sidebar.iconsOnly', rebuildNav, 'Turn off to show labels under the icons.'),
      selCtl('Position', 'sidebar.position', [['left', tr('Left')], ['right', tr('Right')], ['top', tr('Top')], ['bottom', tr('Bottom')]], applySidebarPosition),
      orderList('sidebar.items', NAV_IDS, (id) => tr(NAV[id].label), { locked: ['settings'], after: rebuildNav }),
      el('div', { className: 'note', textContent: 'Pin instances from the right-click menu in the library.' })),
    panel('Home',
      selCtl('Start page', 'home.startTab', startTabs.map(([v, l]) => [v, tr(l)])),
      rangeCtl('Recently played', 'home.recentCount', { min: 1, max: 20, fmt: (v) => String(v) }, () => {}),
      orderList('home.sections', HOME_IDS, (id) => tr({ recent: 'Jump back in', updates: 'Updates', packs: 'Popular modpacks', favinst: 'Favorite instances', stats: 'This week' }[id]), { after: applyHomeLayout, off: HOME_OFF })));
}

function buildLibrarySettings(box) {
  box.replaceChildren(
    panel('Search results',
      selCtl('Browsing lists', 'search.mode', [['infinite', 'Endless scrolling'], ['pages', 'Numbered pages']], () => { D.refresh = true; },
        'Mods, resource packs, shaders and modpacks in Discover and in the add dialogs. Endless scrolling loads more while you scroll.')),
    panel('Library',
      swCtl('Show toolbar above the library', 'library.showToolbar', renderLibrary, 'View, size, sorting, filter and groups. These can also be set here.'),
      ctl('Groups', el('button', { className: 'm-btn', textContent: '+ Group', onclick: newGroup })),
      selCtl('View', 'library.view', [['cards', 'Cards'], ['list', 'List'], ['compact', 'Compact']], renderLibrary),
      selCtl('Sort by', 'library.sortBy', [['lastPlayed', 'Last played'], ['name', 'Name'], ['playtime', 'Playtime'], ['created', 'Created'], ['manual', 'Manual order']], renderLibrary),
      swCtl('Favorites first', 'library.favoritesFirst', renderLibrary),
      ctl('Shown on cards', checkGroup('library.cardFields', [['version', tr('Version')], ['loader', tr('Loader')], ['playtime', tr('Playtime')], ['lastPlayed', tr('Last played')]], renderLibrary))),
    panel('Instance page',
      selCtl('Layout', 'instancePage.layout', [['modern', 'Modern'], ['classic', 'Classic']], () => refresh(), 'Modern looks like the Modrinth app. Classic is the original two-column manager.'),
      selCtl('Default tab', 'instancePage.defaultTab', ALL_MTABS.map((v) => [v, tr(MTAB_LABELS[v])])),
      ctl('Visible tabs', checkGroup('instancePage.visibleTabs', ALL_MTABS.map((v) => [v, tr(MTAB_LABELS[v])]), applyInstanceTabs)),
      ctl('Content list columns', checkGroup('instancePage.contentColumns', [['version', tr('Version')], ['file', tr('File')], ['type', tr('Type')]], () => { if (M.inst) renderMRows(); }))));
}
const MTAB_LABELS = { content: 'Content', worlds: 'Worlds', screenshots: 'Screenshots', files: 'Files', logs: 'Logs', options: 'Options' };

// ---------- behavior ----------
const INTERVALS = [[0, 'Off'], [6, 'Every 6 hours'], [12, 'Every 12 hours'], [24, 'Every day'], [168, 'Every week']];

const SOUND_LABELS = { click: 'Button clicks', launch: 'Game starts', ready: 'Game is ready', crash: 'Game crashed' };
const SOUND_KINDS = [['none', 'None'], ['tick', 'Tick'], ['pop', 'Pop'], ['chime', 'Chime'], ['ding', 'Ding'], ['sweep', 'Sweep'], ['fanfare', 'Fanfare'], ['low', 'Low tone'], ['custom', 'Own file…']];

// Stored sound files that no event uses any more are deleted.
function pruneSounds() {
  const keep = SOUND_EVENTS.map((ev) => S.data.sounds[ev]).filter((x) => x.kind === 'custom' && x.file).map((x) => x.file);
  invoke('prune_sounds', { keep }).catch(() => {});
  forgetCustomSounds();
}

async function chooseSound(ev) {
  let path = null;
  try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Sound', extensions: ['mp3', 'wav', 'ogg', 'oga', 'flac', 'm4a'] }] }); } catch (e) { setStatus(String(e), true); return false; }
  if (!path) return false;
  try {
    const file = await invoke('import_sound', { path });
    S.data.sounds[ev] = { kind: 'custom', file, name: String(path).split(/[\\/]/).pop() };
    saveSettingsSoon();
    pruneSounds();
    return true;
  } catch (e) { setStatus(String(e), true); return false; }
}

function buildSoundsPanel(rebuild) {
  const rows = SOUND_EVENTS.map((ev) => {
    const slot = S.data.sounds[ev];
    const sel = el('select', {}, ...SOUND_KINDS.map(([v, l]) => el('option', { value: v, textContent: l })));
    sel.value = slot.kind;
    sel.onchange = async () => {
      if (sel.value === 'custom') {
        if (!(await chooseSound(ev))) { sel.value = S.data.sounds[ev].kind; return; }
      } else {
        S.data.sounds[ev] = { kind: sel.value, file: '' };
        saveSettingsSoon();
        pruneSounds();
      }
      playSound(ev, true);
      rebuild();
    };
    const test = el('button', { textContent: '▶', title: 'Test', onclick: () => playSound(ev, true) });
    test.dataset.nosound = '1';
    const parts = [sel, test];
    if (slot.kind === 'custom') parts.push(el('button', { textContent: 'Change…', onclick: async () => { if (await chooseSound(ev)) { playSound(ev, true); rebuild(); } } }));
    return ctl(SOUND_LABELS[ev], el('div', { className: 'o-icon-btns' }, ...parts), slot.kind === 'custom' && slot.name ? slot.name : undefined);
  });
  return panel('Sounds',
    swCtl('Play sounds', 'sounds.enabled', () => {}),
    rangeCtl('Volume', 'sounds.volume', { min: 0, max: 1, step: 0.05, fmt: (v) => Math.round(v * 100) + ' %', live: false }, () => playSound('click', true)),
    ...rows,
    el('div', { className: 'note', textContent: 'Own files: MP3, WAV, OGG, FLAC or M4A, up to 6 MB. They are copied into the Nyx settings folder.' }));
}

function buildBehavior(box) {
  const intervalSel = el('select', { onchange: (e) => { setCfg('behavior.updates.intervalHours', +e.target.value); scheduleUpdateChecks(); } },
    ...INTERVALS.map(([v, l]) => el('option', { value: v, textContent: l })));
  intervalSel.value = String(S.data.behavior.updates.intervalHours);
  box.replaceChildren(
    panel('Game start',
      selCtl('Launcher while the game runs', 'behavior.onLaunch', [['keep', 'Stay open'], ['minimize', 'Minimize'], ['hide', 'Hide until the game closes']], null,
        'Nyx needs to stay running to count playtime and show logs, so it is hidden instead of closed.'),
      swCtl('Show the log automatically', 'behavior.autoShowLogs', null, 'Opens the Logs tab of the instance when the game starts.'),
      swCtl('Notify when the game closes', 'behavior.notifyOnExit'),
      swCtl('Notify when the game crashes', 'behavior.notifyOnCrash')),
    panel('In the game',
      swCtl('Nyx menu theme', 'inGame.menuTheme', () => buildBehavior(box),
        'Gives the Minecraft title screen the launcher look: night sky background, NYX logo and buttons in your accent color.'),
      menuPreview(),
      el('div', { className: 'note', textContent: 'A resource pack is created in the instance folder when the game starts and sits below your own packs. Buttons and option screens need Minecraft 1.20.2 or newer, older versions only get the background and logo. A custom layout of the menu is not possible with a resource pack. Single instances can differ: see Options of the instance.' })),
    buildSoundsPanel(() => buildBehavior(box)),
    panel('Updates',
      swCtl('Check for updates on start', 'behavior.updates.checkOnStart'),
      ctl('Check regularly', intervalSel),
      swCtl('Install mod updates automatically', 'behavior.updates.autoUpdateMods', null, 'Mods, resource packs and shaders of instances that are not running. Modpacks always ask first.'),
      swCtl('Hint at the start when a modpack has an update', 'behavior.updates.packHint', null, 'Looks at the pack when you press Play. Without internet the game just starts, and the check never waits longer than a few seconds. You can skip a version once and are not asked about it again.')),
    panel('Confirmations',
      swCtl('Ask before deleting', 'behavior.confirmDialogs.delete', null, 'Instances, files, mods, accounts and themes.'),
      swCtl('Ask before updating', 'behavior.confirmDialogs.update', null, 'Modpack updates and changing the installation.')));
}

// A small picture of how the title screen will look, from the colors the backend uses.
function menuPreview() {
  const c = S.data.inGame.colors;
  const view = el('div', { className: 'menu-preview' + (S.data.inGame.menuTheme ? '' : ' off') },
    el('div', { className: 'mp-logo', textContent: 'NYX' }),
    ...['Singleplayer', 'Multiplayer', 'Options'].map((l, k) => el('div', { className: 'mp-btn' + (k === 1 ? ' hot' : ''), textContent: l })));
  view.style.setProperty('--mp-bg', c.bg);
  view.style.setProperty('--mp-accent', c.accent);
  return view;
}

// ---------- shortcuts ----------
const SHORTCUT_ACTIONS = [
  ['quickSearch', 'Quick search'], ['goHome', 'Go to Home'], ['goLibrary', 'Go to Library'], ['goDiscover', 'Go to Discover'],
  ['goSettings', 'Go to Settings'], ['newInstance', 'New instance'], ['checkUpdates', 'Check for updates'],
  ['playLast', 'Play last played instance'], ['toggleHovered', 'Play or stop instance under the cursor'],
];

function comboFromEvent(e) {
  if (['Control', 'Shift', 'Alt', 'Meta'].includes(e.key)) return null;
  const key = e.key.length === 1 ? e.key.toUpperCase() : e.key;
  const mods = [e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Meta'].filter(Boolean);
  const fKey = /^F\d{1,2}$/.test(key);
  if (!fKey && !mods.some((m) => m !== 'Shift')) return null; // plain keys would break typing
  return [...mods, key === ' ' ? 'Space' : key].join('+');
}

function buildShortcuts(box) {
  const rows = el('div', { style: 'display:flex;flex-direction:column;gap:10px' });
  let recording = null;
  const render = () => {
    rows.replaceChildren(...SHORTCUT_ACTIONS.map(([id, label]) => {
      const combo = S.data.shortcuts[id] || '';
      const cap = el('button', { className: 'cap' + (recording === id ? ' rec' : ''), textContent: recording === id ? tr('Press keys…') : (combo || tr('Not set')),
        onclick: () => {
          recording = id;
          render();
          const onKey = (e) => {
            e.preventDefault();
            e.stopPropagation();
            if (e.key === 'Escape') { recording = null; document.removeEventListener('keydown', onKey, true); return render(); }
            const c = comboFromEvent(e);
            if (!c) return;
            document.removeEventListener('keydown', onKey, true);
            const clash = SHORTCUT_ACTIONS.find(([o]) => o !== id && S.data.shortcuts[o] === c);
            if (clash) { toast(t('{0} is already used for "{1}"', [c, tr(clash[1])]), true); recording = null; return render(); }
            setCfg(`shortcuts.${id}`, c);
            recording = null;
            render();
          };
          document.addEventListener('keydown', onKey, true);
        } });
      return el('div', { className: 'sc-row' }, el('span', { textContent: label }), cap,
        el('button', { className: 'm-btn', textContent: 'Clear', onclick: () => { setCfg(`shortcuts.${id}`, ''); render(); } }));
    }));
  };
  render();
  box.replaceChildren(panel('Keyboard shortcuts', rows,
    el('div', { className: 'note', textContent: 'Every shortcut needs Ctrl, Alt or Meta (or is an F key). Click a field and press the keys.' }),
    el('div', {}, el('button', { textContent: 'Reset to defaults', onclick: () => { S.data.shortcuts = clone(DEFAULT_SETTINGS.shortcuts); saveSettingsSoon(); buildShortcuts(box); } }))));
}

// ---------- backup ----------
// ---------- instance sync ----------
// One instance is the source, its settings are copied into the others: when you create one, before every
// start and/or when a game ends (with a preview, optionally the other way round). Every replaced file is kept
// in a snapshot, so a sync can be undone. Mods and worlds are never synced automatically (see syncx.rs).
const SYNC_CATS = [
  ['options', 'All game settings', 'Controls, video and sound in one go'],
  ['options_keys', 'Controls', 'Only the key bindings'],
  ['options_video', 'Video', 'Render distance, field of view, graphics, frame rate and similar'],
  ['options_sound', 'Sound', 'Volumes and subtitles'],
  ['servers', 'Server list', 'The servers of the Multiplayer screen'],
  ['resourcepacks', 'Resource packs', 'The packs in the resourcepacks folder'],
  ['shaders', 'Shader packs', 'With their settings'],
  ['config', 'Mod settings', 'The config folder. Modpack instances keep their own.'],
];
const SYNC_EVERYTHING = ['options', 'servers', 'resourcepacks', 'shaders', 'config'];
const SYNC_CREATE = [['ask', 'Ask me'], ['always', 'Copy automatically'], ['never', 'Do nothing']];
const SYNC_EXIT = [['off', 'Never'], ['ask', 'Ask me, with a preview'], ['auto', 'Copy automatically']];
const SYNC_TARGETS = [['all', 'All instances'], ['selected', 'Only the ones I pick'], ['group', 'One group'], ['tag', 'One tag']];
const syncCatName = (k) => tr((SYNC_CATS.find(([c]) => c === k) || [k, k])[1]);

// Whether any category has a source (the default one or its own)
const syncHasSource = (s) => !!s.source || (s.categories || []).some((k) => s.sources && s.sources[k]);

async function buildSync(box) {
  let all = [];
  try { all = await invoke('list_instances'); } catch (e) { setStatus(String(e), true); }
  const s = S.data.instanceSync;
  const known = (id) => all.some((i) => i.id === id);
  if (s.source && !known(s.source)) setCfg('instanceSync.source', '');
  if (!s.sources || typeof s.sources !== 'object') s.sources = {};
  for (const k of SYNC_CATS.map(([c]) => c)) if (typeof s.sources[k] !== 'string' || (s.sources[k] && !known(s.sources[k]))) s.sources[k] = '';
  const rebuild = () => buildSync(box);
  const modePanel = panel('Mode',
    selCtl('How the settings are shared', 'instanceSync.mode',
      [['shared', tr('Shared: all joined instances use the same settings')], ['main', tr('Main instance: one instance hands its settings out')]], rebuild,
      'Switching changes no files. Your settings stay as they are until the next sync.'));
  if (s.mode !== 'main') { box.replaceChildren(modePanel, ...sharedSyncPanels(all, rebuild)); return; }
  const label = (i) => `${i.name} · ${i.mc_version} · ${LOADER_NAMES[i.loader] || i.loader}`;

  const sourceOpts = [['', tr('None (sync is off)')], ...all.map((i) => [i.id, label(i)])];
  const takeAll = el('button', { className: 'm-btn', textContent: 'Take everything from the source', disabled: !s.source,
    onclick: () => { setCfg('instanceSync.categories', [...SYNC_EVERYTHING]); setCfg('instanceSync.sources', {}); rebuild(); } });
  const panels = [modePanel, panel('Source instance',
    selCtl('Take settings from', 'instanceSync.source', sourceOpts, rebuild,
      'This instance is the template. Its settings are copied into the other instances.'),
    ctl('Everything from one instance', takeAll, 'Turns on all categories and removes the sources chosen per category.'))];

  const catBox = el('div', { className: 'ctl' },
    el('div', { className: 'l' }, el('span', { textContent: 'Copy these' }),
      el('small', { textContent: 'Mods and worlds are not part of this because they depend on the Minecraft version. You can still copy them by hand from the instance page.' })),
    checkGroup('instanceSync.categories', SYNC_CATS.map(([k, l]) => [k, tr(l)]), rebuild));
  const whatPanel = panel('What is synced', catBox,
    el('div', { className: 'note', textContent: 'Same-named files in the other instances are replaced. Every replaced file is kept in a snapshot first, so you can undo the last sync in the options of the instance. An instance with another Minecraft version may reset settings it does not understand.' }));
  if (s.categories.includes('servers')) {
    whatPanel.append(selCtl('Server list', 'instanceSync.serverList', [['merge', tr('Add the servers that are missing')], ['replace', tr('Replace the list')]], null,
      'Adding keeps the servers of the other instance and only appends new addresses.'));
  }
  panels.push(whatPanel);

  if (s.categories.length) {
    const own = s.categories.map((k) => selCtl(syncCatName(k), `instanceSync.sources.${k}`,
      [['', s.source ? tr('Default source') : tr('No source')], ...all.map((i) => [i.id, label(i)])], rebuild));
    panels.push(panel('Source per category', el('div', { className: 'note', textContent: 'Take a category from another instance, for example the controls from one and the video settings from another.' }), ...own));
  }

  if (syncHasSource(s)) {
    const t = s.targets;
    const targetCtl = [selCtl('Instances', 'instanceSync.targets.mode', SYNC_TARGETS.map(([v, l]) => [v, tr(l)]), rebuild,
      'Which instances take part. A source is never overwritten by itself.')];
    if (t.mode === 'selected') {
      const picks = all.filter((i) => i.id !== s.source);
      targetCtl.push(picks.length
        ? ctl('Take part', checkGroup('instanceSync.targets.ids', picks.map((i) => [i.id, i.name]), null))
        : el('div', { className: 'note', textContent: 'There is no other instance.' }));
    } else if (t.mode === 'group') {
      const groups = S.data.library.groups || [];
      targetCtl.push(groups.length
        ? selCtl('Group', 'instanceSync.targets.group', [['', tr('Choose a group')], ...groups.map((g) => [g.id, g.name])], null)
        : el('div', { className: 'note', textContent: 'You have no groups yet. Create one in the library with + Group.' }));
    } else if (t.mode === 'tag') {
      const tags = allTags();
      targetCtl.push(tags.length
        ? selCtl('Tag', 'instanceSync.targets.tag', [['', tr('Choose a tag')], ...tags.map((x) => [x, x])], null)
        : el('div', { className: 'note', textContent: 'No instance has a tag yet.' }));
    }
    const off = (s.never || []).filter(known).length;
    targetCtl.push(el('div', { className: 'note', textContent: off
      ? t('{0} instance(s) are switched off and never take part (instance options > Instance sync).', [off])
      : 'You can switch an instance off in its options (Instance sync). It then never takes part.' }));
    panels.push(panel('Which instances take part', ...targetCtl));

    const others = all.filter((i) => i.id !== s.source);
    const nowBtn = el('button', { className: 'm-btn', textContent: 'Preview and copy now', disabled: !others.length || !s.categories.length, onclick: () => syncAllNow(all, nowBtn) });
    const when = [
      selCtl('New instance', 'instanceSync.onCreate', SYNC_CREATE.map(([v, l]) => [v, tr(l)]), null,
        'What happens right after you create an instance.'),
      swCtl('Before every start', 'instanceSync.beforeLaunch', null,
        'Takes over the settings of the source each time an instance starts. Changes you make in another instance are replaced by the source at the next start. The source itself is never changed.'),
      selCtl('When a game ends', 'instanceSync.afterExit', SYNC_EXIT.map(([v, l]) => [v, tr(l)]), rebuild,
        'Right after you close the game. With a preview you see what would change before anything is written.'),
    ];
    if (s.afterExit !== 'off') {
      when.push(swCtl('Reverse direction', 'instanceSync.reverse', null,
        'At the end of a game the instance hands its settings back to the source instead of taking them. With "Before every start" a change you make in any instance reaches all the others.'));
    }
    when.push(ctl('Right now', nowBtn, 'Shows what would change in every instance first. Skips instances whose game is running.'));
    panels.push(panel('When it is synced', ...when));
  } else {
    panels.push(el('div', { className: 'note', textContent: 'Choose a source instance to turn this on.' }));
  }
  box.replaceChildren(...panels);
}

// ---------- instance sync: shared (no source, like Modrinth) ----------
// Every instance that takes part gets the shared settings when it starts and writes its changes back
// when its game ends. Taking part is switched on here or in the options of an instance.
function sharedSyncPanels(all, rebuild) {
  const s = S.data.instanceSync;
  const joined = s.joined || [];
  const catBox = el('div', { className: 'ctl' },
    el('div', { className: 'l' }, el('span', { textContent: 'Sync these' }),
      el('small', { textContent: 'Controls, video and sound are synced line by line, so the rest of each options file stays. Mods and worlds are not synced.' })),
    checkGroup('instanceSync.categories', SYNC_CATS.filter(([k]) => k !== 'options').map(([k, l]) => [k, tr(l)]), rebuild));
  const joinBox = el('div', { className: 'sync-list' }, ...all.map((i) => el('label', { className: 'check' },
    el('input', { type: 'checkbox', checked: joined.includes(i.id), onchange: (e) => {
      const cur = (S.data.instanceSync.joined || []).filter((x) => x !== i.id);
      if (e.target.checked) cur.push(i.id);
      setCfg('instanceSync.joined', cur);
      rebuild();
    } }),
    el('span', { textContent: i.name }))));
  const takers = joined.filter((id) => all.some((i) => i.id === id)).length;
  const nowBtn = el('button', { className: 'm-btn', textContent: 'Sync now', disabled: !takers || !s.categories.length,
    onclick: () => syncAllNow(all, nowBtn) });
  return [
    panel('What is synced', catBox,
      el('div', { className: 'note', textContent: 'Server lists are replaced, not merged: the list of the last instance that ended a game is used.' })),
    panel('Which instances take part', joinBox,
      el('div', { className: 'note', textContent: 'Taking part is switched on here or in the options of an instance. It applies at the next start.' })),
    panel('When it is synced',
      el('div', { className: 'note', textContent: 'On start every instance that takes part gets the shared settings. When its game ends it writes its changes back, so the last instance that ends a game wins. Replaced files are kept in a snapshot, so you can undo a sync in the options of the instance.' }),
      ctl('Right now', nowBtn, 'Shows what would change in every instance first. Skips instances whose game is running.')),
  ];
}

// A new instance takes part right away and takes over the shared settings.
async function joinNewInstance(inst) {
  const s = S.data.instanceSync;
  if (!(s.categories || []).length) return;
  if (!(s.joined || []).includes(inst.id)) setCfg('instanceSync.joined', [...(s.joined || []), inst.id]);
  await flushSettings();
  try {
    const r = await invoke('sync_instance', { id: inst.id });
    if (r) toast(t('Copied {0} files from {1} into {2}', [r.files, r.from, inst.name]));
  } catch (e) { setStatus(String(e), true); }
}

async function syncAllNow(all, btn) {
  const src = all.find((i) => i.id === S.data.instanceSync.source);
  const shared = S.data.instanceSync.mode !== 'main';
  const targets = shared
    ? all.filter((i) => (S.data.instanceSync.joined || []).includes(i.id))
    : all.filter((i) => i.id !== (src && src.id));
  await flushSettings();
  btn.disabled = true;
  setStatus('Looking at the files…');
  let pending = 0, bytes = 0, inst = 0;
  for (const i of targets) {
    try {
      const p = await invoke('sync_preview', { id: i.id, reverse: false });
      if (p.pending) { pending += p.pending; inst++; bytes += p.targets.reduce((n, x) => n + (x.bytes || 0), 0); }
    } catch (e) { /* an instance that cannot be read is skipped below as well */ }
  }
  btn.disabled = false;
  setStatus('');
  if (!pending) { toast(t('Everything is already the same. Nothing to copy.')); return; }
  if (!(await confirmDialog('Copy to all instances?', t('{0} files ({1}) in {2} instances would be new or replaced. Replaced files are kept, so each instance can undo it.', [pending, fmtSize(bytes), inst]), 'Copy'))) return;
  btn.disabled = true;
  let done = 0, failed = 0, files = 0;
  for (const [n, i] of targets.entries()) {
    setStatus(t('Copying to {0}: {1}/{2}', [i.name, n + 1, targets.length]));
    try { const r = await invoke('sync_instance', { id: i.id }); if (r) { done++; files += r.files; } } catch (e) { failed++; }
  }
  btn.disabled = false;
  setStatus(failed ? t('Copied into {0} of {1} instances, {2} could not be updated (is the game running?)', [done, targets.length, failed]) : t('Copied {0} files into {1} instances', [files, done]), !!failed);
}

// Called right after an instance was created. Asks or copies on its own, depending on the setting.
async function offerInstanceSync(inst) {
  const s = S.data.instanceSync;
  if (!inst || !s) return;
  if (s.mode !== 'main') { await joinNewInstance(inst); return; }
  if (s.onCreate === 'never' || !(s.categories || []).length || !syncHasSource(s)) return;
  let p;
  try { p = await invoke('sync_preview', { id: inst.id, reverse: false }); } catch (e) { return; }
  if (!p.pending) return; // not part of the sync, or already the same
  if (s.onCreate === 'ask') {
    const what = s.categories.map(syncCatName).join(', ');
    const from = [...new Set(p.targets.map((x) => x.from))].join(', ');
    if (!(await confirmDialog('Copy your settings?', t('Copy {0} from \"{1}\" into \"{2}\"?', [what, from, inst.name]), 'Copy'))) return;
  }
  try {
    const r = await invoke('sync_instance', { id: inst.id });
    if (r) toast(t('Copied {0} files from {1} into {2}', [r.files, r.from, inst.name]));
  } catch (e) { setStatus(String(e), true); }
}

function buildBackup(box) {
  box.replaceChildren(
    panel('Backup',
      el('div', { className: 'note', textContent: 'One file with all settings, your own themes and the background image. Playtime statistics, instances and accounts are not part of it.' }),
      el('div', { className: 'o-icon-btns' },
        el('button', { className: 'primary', textContent: 'Export…', onclick: exportBackup }),
        el('button', { textContent: 'Import…', onclick: importBackup }))),
    panel('Reset',
      el('div', { className: 'note', textContent: 'Sets the look back to the defaults. Library, groups and instance settings stay.' }),
      el('div', {}, el('button', { className: 'primary danger', textContent: 'Reset appearance', onclick: resetAppearance }))));
}

async function exportBackup() {
  await flushSettings();
  let path = null;
  const stamp = new Date().toISOString().slice(0, 10);
  try { path = await window.__TAURI__.dialog.save({ defaultPath: `nyx-backup-${stamp}.json`, filters: [{ name: 'Nyx backup', extensions: ['json'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try { await invoke('export_backup', { settings: S.data, path }); setStatus('Backup saved'); } catch (e) { setStatus(String(e), true); }
}

async function importBackup() {
  if (S.readOnly) { setStatus('The settings file is read-only (written by a newer Nyx).', true); return; }
  let path = null;
  try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Nyx backup', extensions: ['json'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  if (!(await confirmDialog('Import backup?', 'All current settings are replaced by the ones in the backup.', 'Import'))) return;
  try {
    const res = await invoke('import_backup', { path });
    S.data = res.settings;
    bgCache = { name: null, url: null };
    await loadThemes();
    applyAppearance();
    setLanguage(S.data.language);
    rerenderAll();
    setStatus(t('Backup imported ({0} themes)', [res.themes]));
  } catch (e) { setStatus(String(e), true); }
}

async function resetAppearance() {
  if (!(await confirmDialog('Reset appearance?', 'Theme, colors, background and fine tuning go back to the defaults.', 'Reset'))) return;
  S.data.appearance = clone(DEFAULT_SETTINGS.appearance);
  await flushSettings();
  invoke('prune_backgrounds', { keep: '' }).catch(() => {});
  applyAppearance();
  buildAppearance($('#set-appearance'));
}
