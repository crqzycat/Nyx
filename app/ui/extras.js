// Quick search, shortcuts, update scheduler, notifications and the per-instance option panels.

// ---------- re-render after a language change or a backup import ----------
function rerenderAll() {
  applyAppearance();
  buildNav();
  renderAccounts();
  $('#setTabs').replaceChildren();
  showSettingsTab(settingsTab);
  $('#libToolbar').replaceChildren();
  refresh();
  applyHomeLayout();
  loadHome();
  if (currentTab === 'stats') loadStats();
  if (currentTab === 'skins') loadSkins();
  if (currentTab === 'servers') renderServers();
  if (M.inst && currentTab === 'mdetail') { applyInstanceTabs(); renderMHeader(); renderMRows(); fillOptions(); }
}

// ---------- notifications ----------
async function notify(title, body) {
  const n = window.__TAURI__ && window.__TAURI__.notification;
  if (!n) return;
  try {
    let ok = await n.isPermissionGranted();
    if (!ok) ok = (await n.requestPermission()) === 'granted';
    if (ok) n.sendNotification({ title, body });
  } catch (e) { /* notifications are optional */ }
}

function onGameRunning(id) {
  if (S.data.behavior.autoShowLogs && layout() === 'modern') openInstanceTab(id, 'logs');
}

function onGameExited(id, name, crashed, code) {
  const b = S.data.behavior;
  if (document.hasFocus()) return;
  if (crashed && b.notifyOnCrash) notify(name, t('The game crashed (exit code {0}).', [code ?? '?']));
  else if (!crashed && b.notifyOnExit) notify(name, t('The game was closed.'));
}

// ---------- shortcuts and quick search ----------
const QS = { items: [], sel: 0 };

function qsScore(q, text) {
  if (!q) return 1;
  text = text.toLowerCase();
  if (text.startsWith(q)) return 4;
  if (text.split(/[\s._-]+/).some((w) => w.startsWith(q))) return 3;
  if (text.includes(q)) return 2;
  let k = 0;
  for (const ch of text) if (ch === q[k]) k++;
  return k === q.length ? 1 : 0;
}

function qsActions() {
  return [
    { label: tr('Home'), run: () => showTab('home') }, { label: tr('Library'), run: () => showTab('instances') },
    { label: tr('Discover'), run: () => showTab('discover') }, { label: tr('Skins'), run: () => showTab('skins') }, { label: tr('Statistics'), run: () => showTab('stats') },
    { label: tr('Settings'), run: () => showTab('settings') },
    { label: tr('New instance'), run: () => { showTab('instances'); openNew(); } },
    { label: tr('Check for updates'), run: () => { showTab('home'); $('#homeCheck').click(); } },
  ];
}

function qsBuild(query) {
  const q = query.trim().toLowerCase();
  const insts = sortedInstances(LIB.list).map((i) => ({
    inst: i, label: i.name, desc: `${i.mc_version} · ${loaderLabel(i)}${(peekMeta(i.id).tags || []).length ? ' · ' + peekMeta(i.id).tags.join(', ') : ''}`,
    score: Math.max(qsScore(q, i.name), qsScore(q, (peekMeta(i.id).tags || []).join(' ')) ? 1 : 0, qsScore(q, i.mc_version) ? 1 : 0),
  }));
  const shownInsts = insts.filter((x) => x.score > 0).sort((a, b) => b.score - a.score).slice(0, q ? 8 : 6);
  const acts = qsActions().map((a) => ({ ...a, score: qsScore(q, a.label) })).filter((a) => a.score > 0).slice(0, q ? 5 : 4);
  return [...shownInsts, ...acts];
}

function renderQs() {
  const box = $('#qsList');
  box.replaceChildren();
  QS.items.forEach((it, k) => {
    const icon_ = el('div', { className: 'ico' });
    if (it.inst) { icon_.style.cssText = coverCss(it.inst.id); icon_.textContent = icons[it.inst.id] ? '' : (it.inst.name[0] || '?').toUpperCase(); }
    else icon_.textContent = '›';
    box.append(el('div', { className: 'qs-item' + (k === QS.sel ? ' sel' : ''), onclick: () => qsRun(it, false), onmousemove: () => { if (QS.sel !== k) { QS.sel = k; renderQs(); } } },
      icon_, el('div', { className: 'grow' }, el('div', { className: 't', textContent: it.label }), el('div', { className: 'd', textContent: it.inst ? it.desc : tr('Action') })),
      ...(it.inst && games[it.inst.id] ? [el('span', { className: 'chip', textContent: games[it.inst.id] === 'running' ? 'Running' : 'Starting…' })] : [])));
  });
  if (!QS.items.length) box.append(el('div', { className: 'lib-empty', textContent: 'No matches.' }));
  box.children[QS.sel]?.scrollIntoView?.({ block: 'nearest' });
}

function openQuickSearch() {
  const input = $('#qsInput');
  input.value = '';
  QS.items = qsBuild('');
  QS.sel = 0;
  $('#qs').hidden = false;
  renderQs();
  input.focus();
}
const closeQuickSearch = () => { $('#qs').hidden = true; };

function qsRun(it, openOnly) {
  closeQuickSearch();
  if (!it.inst) return it.run();
  if (openOnly || games[it.inst.id]) openDetail(it.inst.id);
  else { play(it.inst.id); toast(t('Starting {0}…', [it.inst.name])); }
}

$('#qsInput').oninput = (e) => { QS.items = qsBuild(e.target.value); QS.sel = 0; renderQs(); };
$('#qsInput').onkeydown = (e) => {
  if (e.key === 'Escape') { e.preventDefault(); closeQuickSearch(); }
  else if (e.key === 'ArrowDown') { e.preventDefault(); QS.sel = Math.min(QS.items.length - 1, QS.sel + 1); renderQs(); }
  else if (e.key === 'ArrowUp') { e.preventDefault(); QS.sel = Math.max(0, QS.sel - 1); renderQs(); }
  else if (e.key === 'Enter' && QS.items[QS.sel]) { e.preventDefault(); qsRun(QS.items[QS.sel], e.shiftKey); }
};
$('#qs').onmousedown = (e) => { if (e.target === $('#qs')) closeQuickSearch(); };

// Instance under the mouse pointer: a library card or row, or the open instance page.
function hoveredInstanceId() {
  const node = [...document.querySelectorAll('[data-id]:hover')].find((n) => n.draggable);
  if (node) return node.dataset.id;
  const page = $('#mPlay');
  if (page && page.offsetParent !== null && M.inst) return M.inst.id;
  return null;
}

function playLastPlayed() {
  const last = [...(LIB.list || [])].filter((i) => i.last_played).sort((a, b) => b.last_played - a.last_played)[0];
  if (!last) return toast(t('No instance has been played yet'), true);
  if (games[last.id]) return toast(t('{0} is already running', [last.name]), true);
  play(last.id);
  toast(t('Starting {0}…', [last.name]));
}

function toggleHoveredInstance() {
  const id = hoveredInstanceId();
  if (!id) return toast(t('Point at an instance first'), true);
  if (games[id] === 'starting') return toast(t('{0} is still starting', [instName(id)]), true);
  const stopping = games[id] === 'running';
  toggleGame(id);
  toast(t(stopping ? 'Stopping {0}…' : 'Starting {0}…', [instName(id)]));
}

const SHORTCUT_RUN = {
  playLast: playLastPlayed, toggleHovered: toggleHoveredInstance,
  quickSearch: () => ($('#qs').hidden ? openQuickSearch() : closeQuickSearch()),
  goHome: () => showTab('home'), goLibrary: () => showTab('instances'), goDiscover: () => showTab('discover'), goSettings: () => showTab('settings'),
  newInstance: () => { showTab('instances'); openNew(); },
  checkUpdates: () => { showTab('home'); $('#homeCheck').click(); },
};

document.addEventListener('keydown', (e) => {
  const combo = comboFromEvent(e);
  if (!combo) return;
  const hit = Object.keys(SHORTCUT_RUN).find((id) => S.data.shortcuts[id] === combo);
  if (!hit) return;
  if (hit !== 'quickSearch' && document.querySelector('dialog[open]')) return;
  if (hit !== 'quickSearch' && !$('#qs').hidden) return;
  e.preventDefault();
  SHORTCUT_RUN[hit]();
});

// ---------- update scheduler ----------
let updTimer = null;

async function runScheduledCheck() {
  const u = S.data.behavior.updates;
  const res = await checkAllUpdates({ apply: u.autoUpdateMods, quiet: true });
  if (!res) return;
  if (res.rows.length || res.applied) renderUpdateRows(res.rows);
  if (res.applied) setStatus(t('Updated {0} files automatically', [res.applied]));
  else if (res.rows.length) setStatus(t('{0} instance(s) have updates', [res.rows.length]));
  if ((res.rows.length || res.applied) && !document.hasFocus()) {
    notify('Nyx', res.applied ? t('Updated {0} files automatically', [res.applied]) : t('{0} instance(s) have updates', [res.rows.length]));
  }
}

function scheduleUpdateChecks() {
  clearInterval(updTimer);
  const u = S.data.behavior.updates;
  if (u.intervalHours > 0) updTimer = setInterval(runScheduledCheck, u.intervalHours * 3600 * 1000);
}

function initialUpdateCheck() {
  const u = S.data.behavior.updates;
  const due = u.intervalHours > 0 && Date.now() / 1000 - (u.lastCheck || 0) >= u.intervalHours * 3600;
  if (u.checkOnStart || due) setTimeout(runScheduledCheck, 6000);
}

// ---------- instance options: memory, presets, launch options, look ----------
let SYS_MB = 0;
async function initSysMem() { try { SYS_MB = await invoke('system_memory_mb'); } catch (e) { SYS_MB = 0; } }

// Flag sets that work on current Java versions. They replace the field "Extra JVM arguments".
const JAVA_PRESETS = {
  g1: '-XX:+UseG1GC -XX:+ParallelRefProcEnabled -XX:MaxGCPauseMillis=50 -XX:+UnlockExperimentalVMOptions -XX:+DisableExplicitGC -XX:G1NewSizePercent=20 -XX:G1ReservePercent=20 -XX:G1HeapRegionSize=16M -XX:+PerfDisableSharedMem',
  zgc: '-XX:+UseZGC -XX:+DisableExplicitGC',
  none: '',
};

function syncRam() {
  const minI = $('#oMin'), maxI = $('#oMax'), minR = $('#oMinR'), maxR = $('#oMaxR');
  const cap = SYS_MB ? Math.max(1024, Math.floor(SYS_MB / 256) * 256) : 32768;
  for (const r of [minR, maxR]) { r.max = cap; r.min = 256; r.step = 256; }
  minR.value = minI.value; maxR.value = maxI.value;
  const max = +maxI.value, min = +minI.value;
  $('#ramInfo').textContent = SYS_MB ? t('Installed memory: {0} GB. Allocated: {1} GB.', [(SYS_MB / 1024).toFixed(1), (max / 1024).toFixed(1)]) : tr('The installed memory could not be detected.');
  $('#ramMax').style.width = Math.min(100, (max / (SYS_MB || cap)) * 100) + '%';
  let warn = '';
  if (min > max) warn = tr('Minimum is larger than maximum.');
  else if (SYS_MB && max > SYS_MB * 0.8) warn = tr('That is more than 80% of your memory. The system and other programs need some, too.');
  else if (max < 2048) warn = tr('Less than 2 GB can be too little for modded instances.');
  $('#ramWarn').textContent = warn;
}

function wireRam() {
  const pair = (num, range) => {
    range.oninput = () => { num.value = range.value; clampRam(num); syncRam(); };
    num.oninput = () => { if (num.value) syncRam(); };
  };
  const clampRam = (changed) => {
    const minI = $('#oMin'), maxI = $('#oMax');
    if (+minI.value > +maxI.value) { if (changed === minI) maxI.value = minI.value; else minI.value = maxI.value; }
  };
  pair($('#oMin'), $('#oMinR'));
  pair($('#oMax'), $('#oMaxR'));
}

const parseEnv = (text) => {
  const env = [];
  let skipped = 0;
  for (const line of text.split('\n')) {
    if (!line.trim()) continue;
    const m = line.match(/^\s*([A-Za-z_][A-Za-z0-9_]*)\s*=(.*)$/);
    if (m) env.push({ key: m[1], value: m[2] }); else skipped++;
  }
  return { env, skipped };
};

const TAG_SUGGESTIONS = ['Survival', 'PvP', 'Creative', 'Modded', 'Vanilla+', 'Server', 'Testing'];

function renderTagEditor() {
  const id = M.inst.id;
  const tags = peekMeta(id).tags || [];
  const set = (list) => {
    const m = instMeta(id);
    m.tags = list;
    if (!list.length) delete m.tags;
    saveSettingsSoon();
    renderTagEditor();
    decorateMHeader(M.inst);
    renderLibrary();
  };
  $('#kTags').replaceChildren(...tags.map((x) => el('span', { className: 'tag' }, x, el('button', { textContent: '✕', title: 'Remove', onclick: () => set(tags.filter((y) => y !== x)) }))));
  $('#kSugg').replaceChildren(...TAG_SUGGESTIONS.filter((x) => !tags.includes(x)).map((x) => el('button', { className: 'm-btn', textContent: x, onclick: () => tags.length < 8 && set([...tags, x]) })));
  $('#kTagInput').onkeydown = (e) => {
    if (e.key !== 'Enter' && e.key !== ',') return;
    e.preventDefault();
    const v = e.target.value.replace(/,/g, '').trim().slice(0, 20);
    e.target.value = '';
    if (v && !tags.some((x) => x.toLowerCase() === v.toLowerCase()) && tags.length < 8) set([...tags, v]);
  };
}

function fillExtraOptions() {
  const i = M.inst;
  if (!i) return;
  syncRam();
  $('#oPreset').replaceChildren(el('option', { value: '', textContent: 'Choose a preset…' }),
    el('option', { value: 'g1', textContent: 'Optimized G1GC' }), el('option', { value: 'zgc', textContent: 'ZGC (low pauses, more memory)' }), el('option', { value: 'none', textContent: 'No extra flags' }));
  $('#oPreset').onchange = (e) => { if (e.target.value) { $('#oJvm').value = JAVA_PRESETS[e.target.value]; e.target.value = ''; setStatus('Preset applied. Click Save to keep it.'); } };

  const l = peekMeta(i.id).launch || {};
  $('#lWin').checked = !!l.overrideWindow;
  $('#lW').value = l.width || '';
  $('#lH').value = l.height || '';
  $('#lFull').checked = !!l.fullscreen;
  $('#lEnv').value = (l.env || []).map((e) => `${e.key}=${e.value}`).join('\n');
  $('#lPre').value = l.pre || '';
  $('#lPost').value = l.post || '';

  const m = peekMeta(i.id);
  $('#kAccentOn').checked = !!m.accent;
  $('#kAccent').value = m.accent || activeTheme().colors.accent;
  const look = m.look || {};
  $('#kLookOn').checked = !!look.on;
  $('#kLookA').value = HEX6.test(look.a) ? look.a : activeTheme().colors.accent;
  $('#kLookB').value = HEX6.test(look.b) ? look.b : activeTheme().colors.bg;
  $('#kLookPage').checked = !!look.page;
  $('#kPlayStyle').value = ['solid', 'gradient', 'outline', 'pill'].includes(m.playStyle) ? m.playStyle : 'default';
  renderTagEditor();
  $('#kMenu').value = ['on', 'off'].includes(m.menuTheme) ? m.menuTheme : 'default';
}

$('#kMenu').onchange = (e) => {
  const m = instMeta(M.inst.id);
  if (e.target.value === 'default') delete m.menuTheme; else m.menuTheme = e.target.value;
  saveSettingsSoon();
};

$('#lSave').onclick = () => {
  const { env, skipped } = parseEnv($('#lEnv').value);
  const m = instMeta(M.inst.id);
  m.launch = {
    overrideWindow: $('#lWin').checked, fullscreen: $('#lFull').checked,
    width: Math.max(0, Math.round(+$('#lW').value || 0)), height: Math.max(0, Math.round(+$('#lH').value || 0)),
    env, pre: $('#lPre').value.trim(), post: $('#lPost').value.trim(),
  };
  saveSettingsSoon();
  setStatus(skipped ? t('Launch options saved. {0} invalid environment line(s) were ignored.', [skipped]) : 'Launch options saved');
};

function saveAccentChoice() {
  const m = instMeta(M.inst.id);
  if ($('#kAccentOn').checked) m.accent = $('#kAccent').value; else delete m.accent;
  saveSettingsSoon();
  decorateMHeader(M.inst);
  renderLibrary();
}
function saveLookChoice() {
  const m = instMeta(M.inst.id);
  if ($('#kLookOn').checked || $('#kLookPage').checked) {
    m.look = { on: $('#kLookOn').checked, a: $('#kLookA').value, b: $('#kLookB').value, page: $('#kLookPage').checked };
  } else delete m.look;
  const ps = $('#kPlayStyle').value;
  if (ps === 'default') delete m.playStyle; else m.playStyle = ps;
  saveSettingsSoon();
  decorateMHeader(M.inst);
  renderLibrary();
}
$('#kLookOn').onchange = saveLookChoice;
$('#kLookPage').onchange = saveLookChoice;
$('#kLookA').oninput = () => { $('#kLookOn').checked = true; saveLookChoice(); };
$('#kLookB').oninput = () => { $('#kLookOn').checked = true; saveLookChoice(); };
$('#kPlayStyle').onchange = saveLookChoice;
$('#kAccentOn').onchange = saveAccentChoice;
$('#kAccent').oninput = () => { $('#kAccentOn').checked = true; saveAccentChoice(); };
wireRam();

// ---------- import settings and files from another instance ----------
const II_LABELS = {
  options: ['Game settings', 'Controls, video and sound options'],
  servers: ['Server list', 'The servers of the Multiplayer screen'],
  resourcepacks: ['Resource packs', 'The packs in the resourcepacks folder'],
  shaders: ['Shader packs', 'With their settings'],
  config: ['Mod settings', 'The config folder'],
  mods: ['Mods', 'Works only with the same Minecraft version and loader'],
  saves: ['Worlds', 'Copies all worlds'],
};
let iiInstances = [];
let iiState = { same_version: true, same_loader: true };

const iiKeys = () => [...document.querySelectorAll('#iiList input:checked')].map((c) => c.dataset.key);

function iiUpdate() {
  const keys = iiKeys();
  const w = [];
  if (keys.includes('mods') && !(iiState.same_version && iiState.same_loader)) w.push(t('The mods may not work: the other instance uses another Minecraft version or loader.'));
  if ((keys.includes('config') || keys.includes('options')) && !iiState.same_version) w.push(t('The other instance uses another Minecraft version. The game may reset settings it does not understand.'));
  $('#iiWarn').textContent = w.join(' ');
  $('#iiGo').disabled = !keys.length;
}

async function iiPreview() {
  const list = $('#iiList');
  list.replaceChildren(el('p', { className: 'note', textContent: 'Looking at the files…' }));
  $('#iiGo').disabled = true;
  $('#iiWarn').textContent = '';
  let p;
  try { p = await invoke('import_preview', { fromId: $('#iiFrom').value, toId: M.inst.id }); } catch (e) {
    list.replaceChildren(el('p', { className: 'note', textContent: String(e) }));
    return;
  }
  iiState = p;
  const same = p.same_version && p.same_loader;
  const on = { options: true, servers: true, resourcepacks: true, shaders: true, config: same, mods: false, saves: false };
  list.replaceChildren();
  for (const it of p.items) {
    const [name, desc] = II_LABELS[it.key] || [it.key, ''];
    const cb = el('input', { type: 'checkbox', checked: it.present && !!on[it.key], disabled: !it.present, onchange: iiUpdate });
    cb.dataset.key = it.key;
    list.append(el('label', { className: 'check', title: desc },
      cb, el('span', { textContent: name }),
      el('span', { className: 'note', textContent: it.present ? `${fmtSize(it.bytes)} · ${t('{0} files', [it.files])}` : t('Nothing to import') })));
  }
  iiUpdate();
}

$('#oImportFrom').onclick = async () => {
  let all = [];
  try { all = await invoke('list_instances'); } catch (e) { setStatus(String(e), true); return; }
  iiInstances = all.filter((i) => i.id !== M.inst.id);
  if (!iiInstances.length) { setStatus('There is no other instance to import from.', true); return; }
  $('#iiTarget').textContent = t('Into: {0}', [M.inst.name]);
  $('#iiFrom').replaceChildren(...iiInstances.map((i) => el('option', { value: i.id, textContent: `${i.name} · ${i.mc_version} · ${LOADER_NAMES[i.loader] || i.loader}` })));
  $('#instImportDialog').showModal();
  iiPreview();
};
$('#iiFrom').onchange = iiPreview;
$('#iiCancel').onclick = () => $('#instImportDialog').close();
$('#iiGo').onclick = async () => {
  const keys = iiKeys();
  const src = iiInstances.find((i) => i.id === $('#iiFrom').value);
  if (!keys.length || !src) return;
  if ((keys.includes('mods') || keys.includes('saves'))
    && !(await confirmDialog('Replace existing files?', t('Mods and worlds with the same name in "{0}" are replaced for good.', [M.inst.name]), 'Import'))) return;
  $('#instImportDialog').close();
  setStatus(t('Copying from {0}… this can take a while', [src.name]));
  try {
    const r = await invoke('import_from_instance', { fromId: src.id, toId: M.inst.id, categories: keys });
    setStatus(t('Imported {0} files ({1}) from {2}', [r.files, fmtSize(r.bytes), src.name]));
    if (keys.includes('mods')) loadInstalled();
  } catch (e) { setStatus(String(e), true); }
};

// ---------- Bedrock instances (Windows) ----------
// Own section below the Java instances: the Java pages and commands know nothing about them.
const BR = { state: null, cur: null };

async function loadBedrock() {
  try { BR.state = await invoke('bedrock_state'); } catch (e) { BR.state = null; }
  if (currentTab === 'instances') renderLibraryItems();
}

function renderBedrockSection(grid) {
  const st = BR.state;
  if (!st || !st.supported || !st.instances.length) return;
  const head = el('div', { className: 'lib-group-head', style: 'margin-top:24px' },
    el('h3', { textContent: 'Bedrock Edition' }),
    el('span', { className: 'count', textContent: `(${st.instances.length})` }),
    el('span', { className: 'grow' }),
    ...(st.restorable ? [el('button', { className: 'm-btn', textContent: 'Restore normal Bedrock', title: 'Bedrock uses its own data again. Nothing is deleted.', onclick: brRestore })] : []),
    ...(st.found ? [el('button', { className: 'm-btn', textContent: '+ New Bedrock instance', onclick: () => openNew('bedrock') })] : []));
  const list = el('div', { className: 'list' });
  if (!st.found) list.append(el('p', { className: 'note', textContent: 'Minecraft Bedrock was not found. Start it once from the Microsoft Store or the Xbox app.' }));
  if (st.problem) list.append(el('p', { className: 'warn', textContent: st.problem }));
  for (const i of st.instances) list.append(brRow(i));
  grid.append(head, list);
}

function brRow(i) {
  return el('div', { className: 'item' },
    el('div', { className: 'icon home-icon', style: coverStyle(i.name), textContent: (tr(i.name)[0] || 'B').toUpperCase() }),
    el('div', { className: 'grow' },
      el('div', { className: 't', textContent: i.name }),
      el('div', { className: 'd', textContent: i.active ? t('Bedrock · in use right now') : 'Bedrock' })),
    el('button', { className: 'm-btn', textContent: 'Details', onclick: () => brOpen(i) }),
    el('button', { className: 'primary small', textContent: 'Play', onclick: () => brPlay(i) }));
}

async function brPlay(i) {
  setStatus(t('{0}: Preparing…', [tr(i.name)]));
  try {
    await invoke('bedrock_play', { id: i.id });
    setStatus(t('{0}: Minecraft Bedrock is starting…', [tr(i.name)]));
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
}

async function brRestore() {
  try {
    await invoke('bedrock_restore');
    setStatus('Bedrock uses its own data again');
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
}

async function brOpen(i) {
  BR.cur = i;
  $('#brTitle').textContent = tr(i.name);
  $('#brRename').style.display = i.default ? 'none' : '';
  $('#brDelete').style.display = i.default ? 'none' : '';
  $('#brDialog').showModal();
  brFill();
}

async function brFill() {
  const i = BR.cur;
  const wait = () => el('p', { className: 'note', textContent: 'Looking at the files…' });
  $('#brWorlds').replaceChildren(wait());
  $('#brPacks').replaceChildren(wait());
  let d;
  try { d = await invoke('bedrock_details', { id: i.id }); } catch (e) {
    $('#brInfo').textContent = String(e);
    $('#brWorlds').replaceChildren();
    $('#brPacks').replaceChildren();
    return;
  }
  $('#brInfo').textContent = d.path;
  const who = (u) => (u === 'Shared' ? t('Shared') : t('Account folder'));
  const row = (title, sub) => el('div', { className: 'item' }, el('div', { className: 'grow' }, el('div', { className: 't', textContent: title }), el('div', { className: 'd', textContent: sub })));
  $('#brWorlds').replaceChildren(...(d.worlds.length ? d.worlds.map((w) => row(w.name, who(w.user))) : [el('p', { className: 'note', textContent: 'No worlds yet.' })]));
  $('#brPacks').replaceChildren(...(d.packs.length ? d.packs.map((p) => row(p.name, `${t(p.kind === 'resource' ? 'Resource pack' : 'Behavior pack')} · ${who(p.user)}`)) : [el('p', { className: 'note', textContent: 'No packs yet.' })]));
}

$('#brClose').onclick = () => $('#brDialog').close();
$('#brFolder').onclick = () => invoke('bedrock_open_folder', { id: BR.cur.id }).catch((e) => setStatus(String(e), true));
$('#brImport').onclick = async () => {
  let path;
  try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Bedrock', extensions: ['mcpack', 'mcaddon', 'mcworld', 'mctemplate'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try {
    await invoke('bedrock_import_file', { id: BR.cur.id, path });
    setStatus(t('{0}: Minecraft Bedrock opens and imports the file…', [tr(BR.cur.name)]));
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
};
$('#brRename').onclick = async () => {
  const name = await promptDialog('Rename instance', BR.cur.name);
  if (!name) return;
  try {
    await invoke('bedrock_rename', { id: BR.cur.id, name });
    BR.cur.name = name;
    $('#brTitle').textContent = name;
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
};
$('#brDuplicate').onclick = async () => {
  setStatus(t('Copying {0}… this can take a while', [tr(BR.cur.name)]));
  try {
    const c = await invoke('bedrock_duplicate', { id: BR.cur.id });
    setStatus(t('Created "{0}"', [c.name]));
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
};
$('#brDelete').onclick = async () => {
  if (!(await confirmDialog(t('Delete "{0}"?', [BR.cur.name]), 'Worlds and packs of this instance will be lost.', 'Delete', 'delete'))) return;
  try {
    await invoke('bedrock_delete', { id: BR.cur.id });
    $('#brDialog').close();
  } catch (e) { setStatus(String(e), true); }
  loadBedrock();
};
