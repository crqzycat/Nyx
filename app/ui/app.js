
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const win = window.__TAURI__.window.getCurrentWindow();
const $ = (s) => document.querySelector(s);
const games = {}; // instance id -> 'starting' | 'running'
const preparing = new Set(); // instances whose launch is being prepared (modpack check), shown as 'Starting…'
const names = {}; // instance id -> display name

function el(tag, props = {}, ...kids) {
  const e = document.createElement(tag);
  const p = { ...props };
  for (const k of ['textContent', 'title', 'placeholder']) if (typeof p[k] === 'string') p[k] = tr(p[k]);
  Object.assign(e, p);
  e.append(...kids.map((k) => (typeof k === 'string' ? tr(k) : k)));
  return e;
}

$('#min').onclick = () => win.minimize();
$('#max').onclick = () => win.toggleMaximize();
$('#close').onclick = () => win.close();

let currentTab = 'home';

function showTab(name) {
  currentTab = name;
  if (name !== 'mdetail') stopLogs();
  if (name === 'home') loadHome();
  if (name === 'discover') { initDiscover(); if (D.refresh) { D.refresh = false; discoverSearch(); } }
  if (name === 'stats') loadStats();
  if (name === 'skins') loadSkins();
  if (name === 'servers') loadServers();
  if (name === 'settings') onSettingsShown();
  document.querySelectorAll('.tab').forEach((tab) => tab.classList.toggle('active', tab.id === 'tab-' + name));
  markNav();
}

// In-app replacement for window.confirm(). Resolves to true only for the confirm button.
// `kind` ('delete' or 'update') lets the user switch these questions off in the settings.
function confirmDialog(title, text, okLabel = 'Remove', kind = null) {
  if (kind && S.data.behavior.confirmDialogs[kind] === false) return Promise.resolve(true);
  return new Promise((resolve) => {
    const d = $('#confirmDialog');
    $('#confirmTitle').textContent = tr(title);
    $('#confirmText').textContent = tr(text);
    $('#confirmOk').textContent = tr(okLabel);
    d.returnValue = 'cancel';
    d.onclose = () => resolve(d.returnValue === 'ok');
    d.showModal();
  });
}

function setStatus(text, isError = false) {
  const s = $('#status');
  s.onclick = null;
  s.textContent = tr(text);
  s.className = isError ? 'error' : '';
}

// Several games can run at the same time.
function playState(id) {
  if (games[id] === 'running') return { text: 'Stop', danger: true, disabled: false };
  if (games[id] === 'starting' || preparing.has(id)) return { text: 'Starting…', danger: false, disabled: true };
  return { text: 'Play', danger: false, disabled: false };
}

function applyPlayState(btn, id) {
  const st = playState(id);
  btn.textContent = tr(st.text);
  btn.disabled = st.disabled;
  btn.classList.toggle('danger', st.danger);
}

function updateButtons() {
  document.querySelectorAll('.play[data-id]').forEach((b) => applyPlayState(b, b.dataset.id));
  if (current) { applyPlayState($('#dPlay'), current.id); applyPlayState($('#mPlay'), current.id); }
  document.querySelectorAll('.del[data-id], .dup[data-id]').forEach((b) => (b.disabled = !!games[b.dataset.id]));
}

const anyStarting = () => Object.values(games).includes('starting');
const instName = (id) => names[id] || id;

function coverStyle(id) {
  let h = 0;
  for (const c of id) h = (h * 31 + c.charCodeAt(0)) % 60;
  h += 250;
  return `background:linear-gradient(135deg, hsl(${h} 55% 34%), hsl(${h + 35} 60% 16%))`;
}

const LOADER_NAMES = { vanilla: 'Vanilla', fabric: 'Fabric', quilt: 'Quilt', forge: 'Forge', neoforge: 'NeoForge' };
const loaderLabel = (i) => (LOADER_NAMES[i.loader] || i.loader) + (i.loader !== 'vanilla' && i.loader_version ? ' ' + i.loader_version : '');

const icons = {}; // instance id -> custom icon as data URL

async function loadIcons() {
  try {
    const map = await invoke('get_icons');
    for (const k of Object.keys(icons)) delete icons[k];
    Object.assign(icons, map);
  } catch (e) { /* ignore */ }
}

const HEX6 = /^#[0-9a-f]{6}$/i;

// The own gradient of an instance, or null when it is off or its colors are not plain #rrggbb values.
function validLook(l) {
  return l && l.on && HEX6.test(l.a) && HEX6.test(l.b) ? { on: true, a: l.a, b: l.b, page: !!l.page } : null;
}

function coverCss(id) {
  const look = validLook(peekMeta(id).look);
  if (look && !icons[id]) return `background:linear-gradient(135deg, ${look.a}, ${look.b})`;
  return icons[id] ? `background:#000 center / cover no-repeat url("${icons[id]}")` : coverStyle(id);
}

async function duplicateInstance(id) {
  const choice = await choiceDialog('Duplicate instance',
    'Copy the worlds as well? Without worlds the copy has the mods, settings and server list only. Worlds are copied first and removed again, so many large worlds take longer.',
    [['settings', 'Without worlds'], ['all', 'With worlds', 'primary']]);
  if (!choice) return;
  setStatus('Copying instance…');
  try {
    const copy = await invoke('duplicate_instance', { id, keepWorlds: choice === 'all' });
    setStatus(t('Created "{0}"', [copy.name]));
  } catch (e) { setStatus(String(e), true); }
  refresh();
}

function dupButton(i) {
  const btn = el('button', { className: 'dup', textContent: '⧉', title: 'Duplicate', onclick: (e) => { e.stopPropagation(); duplicateInstance(i.id); } });
  btn.dataset.id = i.id;
  return btn;
}

function delButton(i) {
  const btn = el('button', { className: 'del', textContent: '✕', title: 'Delete', onclick: (e) => { e.stopPropagation(); remove(i); } });
  btn.dataset.id = i.id;
  return btn;
}

function playButton(id) {
  const btn = el('button', { className: 'play', textContent: 'Play', onclick: (e) => { e.stopPropagation(); toggleGame(id); } });
  btn.dataset.id = id;
  applyPlayState(btn, id);
  return btn;
}

async function refresh() {
  try {
    const list = await invoke('list_instances');
    await loadIcons();
    for (const i of list) names[i.id] = i.name;
    await onInstancesLoaded(list);
  } finally {
    updateButtons();
    loadBedrock();
  }
}

function toggleGame(id) {
  if (games[id] === 'running') stopGame(id);
  else if (!games[id] && !preparing.has(id)) play(id);
}

async function stopGame(id) {
  setStatus(t('{0}: Stopping…', [instName(id)]));
  try { await invoke('stop', { id }); } catch (e) { setStatus(String(e), true); }
}

async function play(id, world = null) {
  preparing.add(id);
  updateButtons();
  let proceed = false;
  try { proceed = await packHintBeforePlay(id); } finally { preparing.delete(id); }
  if (!proceed) { updateButtons(); return; }
  games[id] = 'starting';
  updateButtons();
  setStatus(t('{0}: Preparing…', [instName(id)]));
  try {
    await invoke('play', { id, world });
  } catch (e) {
    setStatus(t('{0}: {1}', [instName(id), e]), true);
    delete games[id];
    updateButtons();
  }
}

async function remove(i) {
  if (games[i.id]) { setStatus('Stop the instance before deleting it', true); return; }
  if (!(await confirmDialog(t('Delete "{0}"?', [i.name]), 'Worlds and mods of this instance will be lost.', 'Delete', 'delete'))) return;
  try { await invoke('delete_instance', { id: i.id }); } catch (e) { setStatus(String(e), true); }
  refresh();
}

// Heads of the accounts, cut out of the skins. uuid -> data URL
const heads = {};
let accountList = [];

// A plain Steve-like face for offline accounts and accounts without a custom skin
function defaultHead() {
  try {
    const c = document.createElement('canvas');
    c.width = c.height = 64;
    const g = c.getContext('2d');
    const palette = { H: '#3b2a1a', S: '#c58c6b', W: '#ffffff', B: '#4b3f9e', N: '#8a5a44', M: '#5a3d2c' };
    const rows = ['HHHHHHHH', 'HHHHHHHH', 'HSSSSSSH', 'SSSSSSSS', 'SWBSSBWS', 'SSSSSSSS', 'SSSNNSSS', 'SSMMMMSS'];
    rows.forEach((row, y) => [...row].forEach((ch, x) => { g.fillStyle = palette[ch]; g.fillRect(x * 8, y * 8, 8, 8); }));
    return c.toDataURL();
  } catch (e) { return ''; }
}

function cropHead(skinUrl) {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => {
      try {
        const c = document.createElement('canvas');
        c.width = c.height = 64;
        const g = c.getContext('2d');
        g.imageSmoothingEnabled = false;
        g.drawImage(img, 8, 8, 8, 8, 0, 0, 64, 64);
        g.drawImage(img, 40, 8, 8, 8, 0, 0, 64, 64); // hat layer
        resolve(c.toDataURL());
      } catch (e) { resolve(defaultHead()); }
    };
    img.onerror = () => resolve(defaultHead());
    img.src = skinUrl;
  });
}

async function loadHead(a) {
  if (heads[a.uuid] !== undefined) return false;
  let url = null;
  if (a.kind === 'microsoft') { try { url = await invoke('get_skin', { uuid: a.uuid }); } catch (e) { /* default head */ } }
  heads[a.uuid] = url ? await cropHead(url) : defaultHead();
  return true;
}

function headEl(a) {
  const src = heads[a.uuid];
  if (src) return el('img', { className: 'head', src });
  return el('div', { className: 'icon acc-avatar', textContent: a.name[0].toUpperCase() });
}

function renderAccounts() {
  const list = accountList;
  const active = list.find((a) => a.active);
  $('#avatar').replaceChildren(active ? headEl(active) : '?');
  $('#avatar').title = active ? t('{0}: switch account', [active.name]) : tr('No account yet');
  const box = $('#accountList');
  box.replaceChildren();
  if (!list.length) box.append(el('p', { className: 'note', textContent: 'No account yet. Without one the game starts offline as "Player".' }));
  for (const a of list) {
    box.append(el('div', { className: 'item' },
      headEl(a),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: a.name }),
        el('div', { className: 'd', textContent: (a.kind === 'microsoft' ? 'Microsoft' : tr('Offline')) + (a.needs_login ? ' · ' + tr('sign in again') : '') })),
      a.active
        ? el('span', { className: 'chip', textContent: 'In use' })
        : el('button', { className: 'm-btn', textContent: 'Use', onclick: () => useAccount(a.id) }),
      el('button', { className: 'm-icon-btn del', title: 'Remove', onclick: () => removeAccount(a) }, svg(ICON_TRASH))));
  }
  const home = $('#homeTitle');
  if (home) home.textContent = active ? t('Welcome back, {0}', [active.name]) : tr('Welcome back');
  if (!$('#accPop').hidden) renderAccPop();
  refreshSkinPreview();
  renderHeroSkin();
}

async function showAccount() {
  try { accountList = await invoke('list_accounts'); } catch (e) { accountList = []; }
  SKIN_PREVIEW.ready = true;
  renderAccounts();
  const results = await Promise.all(accountList.map(loadHead));
  if (results.some(Boolean)) renderAccounts(); // heads arrived
}

// Quick account switcher at the bottom left
function renderAccPop() {
  const pop = $('#accPop');
  pop.replaceChildren(
    el('div', { className: 'ap-label', textContent: 'Playing as' }),
    ...accountList.map((a) => el('div', { className: 'ap-row', onclick: () => useAccount(a.id) },
      el('span', { className: 'ap-radio' + (a.active ? ' on' : '') }),
      headEl(a),
      el('span', { className: 'ap-name', textContent: a.name }),
      el('button', { className: 'm-icon-btn del', title: 'Remove', onclick: (e) => { e.stopPropagation(); removeAccount(a); } }, svg(ICON_TRASH)))),
    ...(accountList.length ? [] : [el('div', { className: 'note', textContent: 'No account yet.' })]),
    el('button', { className: 'ap-add', textContent: '+ Add Microsoft account', onclick: () => { pop.hidden = true; addMicrosoftAccount(); } }),
    el('button', { className: 'ap-add', textContent: '+ Add offline account', onclick: () => { pop.hidden = true; $('#offPopName').value = ''; $('#offlineDialog').showModal(); } }),
    el('button', { className: 'link', textContent: 'Manage accounts', onclick: () => { pop.hidden = true; showTab('settings'); document.querySelector('.stab[data-set=account]').click(); } }));
}

$('#avatar').onclick = () => {
  const pop = $('#accPop');
  if (pop.hidden) { renderAccPop(); pop.hidden = false; } else pop.hidden = true;
};
document.addEventListener('mousedown', (e) => {
  const pop = $('#accPop');
  if (!pop.hidden && !pop.contains(e.target) && !$('#avatar').contains(e.target)) pop.hidden = true;
});
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') $('#accPop').hidden = true; });

$('#offPopCancel').onclick = () => $('#offlineDialog').close();
$('#offPopAdd').onclick = async () => {
  try {
    await invoke('add_offline_account', { name: $('#offPopName').value });
    setStatus('Offline account added');
    $('#offlineDialog').close();
  } catch (e) { setStatus(String(e), true); }
  showAccount();
};

async function useAccount(id) {
  try { await invoke('set_active_account', { id }); } catch (e) { setStatus(String(e), true); }
  showAccount();
}

async function removeAccount(a) {
  const text = a.kind === 'microsoft' ? 'You can sign in with this account again later.' : 'The offline account is removed.';
  if (!(await confirmDialog(t('Remove "{0}"?', [a.name]), text, 'Remove', 'delete'))) return;
  try { await invoke('remove_account', { id: a.id }); } catch (e) { setStatus(String(e), true); }
  showAccount();
}

async function addMicrosoftAccount() {
  try {
    await invoke('login');
    setStatus('Account added');
  } catch (e) { setStatus(String(e), true); }
  $('#loginDialog').close();
  showAccount();
}
$('#addMs').onclick = addMicrosoftAccount;

$('#addOffline').onclick = async () => {
  try {
    await invoke('add_offline_account', { name: $('#offName').value });
    $('#offName').value = '';
    setStatus('Offline account added');
  } catch (e) { setStatus(String(e), true); }
  showAccount();
};

async function loadVersions() {
  const sel = $('#newVersion');
  const previous = sel.value;
  $('#newCreate').disabled = true;
  try {
    const versions = await invoke('release_versions', { loader: $('#newLoader').value });
    sel.replaceChildren(...versions.map((v) => el('option', { value: v, textContent: v })));
    if (versions.includes(previous)) sel.value = previous;
    $('#newCreate').disabled = false;
  } catch (e) { setStatus(String(e), true); }
}

// The edition choice only shows when Bedrock is installed (Windows).
function setNewEdition(edition) {
  const java = edition === 'java';
  $('#newEdition').value = edition;
  $('#newVersion').parentElement.style.display = java ? '' : 'none';
  $('#newLoader').parentElement.style.display = java ? '' : 'none';
  if (java) loadVersions(); else $('#newCreate').disabled = false;
}

function openNew(edition) {
  $('#newName').value = '';
  const canBedrock = !!(BR.state && BR.state.supported && BR.state.found);
  $('#newEditionWrap').style.display = canBedrock ? '' : 'none';
  $('#newDialog').showModal();
  setNewEdition(canBedrock && edition === 'bedrock' ? 'bedrock' : 'java');
}
$('#newEdition').onchange = () => setNewEdition($('#newEdition').value);
$('#newLoader').onchange = loadVersions;
$('#newCancel').onclick = () => $('#newDialog').close();
$('#newForm').onsubmit = async () => {
  if ($('#newEditionWrap').style.display !== 'none' && $('#newEdition').value === 'bedrock') {
    try {
      const b = await invoke('bedrock_create', { name: $('#newName').value });
      setStatus(t('Created "{0}"', [b.name]));
    } catch (e) { setStatus(String(e), true); }
    loadBedrock();
    return;
  }
  let created = null;
  try {
    created = await invoke('create_instance', { name: $('#newName').value, mcVersion: $('#newVersion').value, loader: $('#newLoader').value });
  } catch (e) { setStatus(String(e), true); }
  await refresh();
  if (created) {
    await offerInstanceSync(created);
    offerFavorites(created);
  }
};


let loginInfo = null;

$('#loginOpen').onclick = () => invoke('open_url', { url: loginInfo.url }).catch((e) => setStatus(String(e), true));
$('#loginCopy').onclick = () => navigator.clipboard.writeText(loginInfo.code).then(() => setStatus('Code copied'));

// The ID is never shown: the backend only says whether an own one is set.
async function loadClientId() {
  try {
    const info = await invoke('get_client_info');
    $('#clientId').value = '';
    $('#clientState').textContent = tr(info.custom ? 'Using your own Azure app. The ID stays hidden.' : 'Using the Nyx login.');
    $('#resetClientId').disabled = !info.custom;
    const note = $('#loginNote');
    note.textContent = tr('This build has no Microsoft client ID. Developers: set CLIENT_ID in core/src/config.rs or enter one under General > Advanced.');
    note.style.display = info.built_in || info.custom ? 'none' : 'block';
  } catch (e) { /* ignore */ }
}
$('#saveClientId').onclick = async () => {
  const value = $('#clientId').value.trim();
  if (!value) { setStatus('Paste a client ID first, or use the Nyx default.', true); return; }
  try {
    await invoke('save_client_id', { clientId: value });
    setStatus('Client ID saved');
    loadClientId();
  } catch (e) { setStatus(String(e), true); }
};
$('#resetClientId').onclick = async () => {
  try {
    await invoke('save_client_id', { clientId: '' });
    setStatus('Back to the Nyx login');
    loadClientId();
  } catch (e) { setStatus(String(e), true); }
};

listen('login-code', (e) => {
  loginInfo = e.payload;
  $('#loginUrl').textContent = e.payload.url;
  $('#loginCode').textContent = e.payload.code;
  if (!$('#loginDialog').open) $('#loginDialog').showModal();
});

listen('progress', (e) => {
  const { id, done, total } = e.payload;
  $('#bar').style.display = 'block';
  $('#bar div').style.width = (total ? (done / total) * 100 : 0) + '%';
  if (!total) setStatus(t('{0}: Installing the mod loader. This can take a few minutes the first time…', [instName(id)]));
  else setStatus(t('{0}: Downloading {1} / {2}', [instName(id), done, total]));
});

function showCrash(id, name, code) {
  setStatus(t('{0} crashed (exit code {1}). Click here to see the log.', [name, code ?? '?']), true);
  const s = $('#status');
  s.classList.add('link');
  s.onclick = async () => {
    s.onclick = null;
    if (layout() === 'modern') { await openModern(id); setMTab('logs'); }
    else invoke('open_folder', { id }).catch((e) => setStatus(String(e), true));
  };
}

const soundStarted = new Set(); // instances whose start sound already played

function handleStatus(e) {
  const { id, state, message, crashed, code } = e.payload;
  const name = instName(id);
  if ($('#loginDialog').open) $('#loginDialog').close();
  if (state === 'installing') { setStatus(t('{0}: Checking files…', [name])); if (!soundStarted.has(id)) { soundStarted.add(id); playSound('launch'); } }
  if (state === 'running') { games[id] = 'running'; setStatus(t('{0} is running', [name])); onGameRunning(id); playSound('ready'); }
  if (state === 'exited' || state === 'error') soundStarted.delete(id);
  if (state === 'exited' && crashed) playSound('crash');
  if (state === 'exited') { delete games[id]; if (crashed) showCrash(id, name, code); else setStatus(t('{0} closed', [name])); onGameExited(id, name, crashed, code); }
  if (state === 'error') { delete games[id]; setStatus(t('{0}: {1}', [name, message]), true); }
  if (state !== 'installing' && !anyStarting()) $('#bar').style.display = 'none';
  updateButtons();
  if (state === 'running' || state === 'exited') refresh();
  if (state === 'exited') refreshMHeader();
  if ((state === 'running' || state === 'exited') && M.inst && activeMTab === 'worlds' && $('#tab-mdetail').classList.contains('active')) loadWorldsTab();
}
listen('status', (e) => {
  try { handleStatus(e); } catch (err) { console.error(err); } finally { updateButtons(); }
});

// ---------- instance detail ----------
const KINDS = { mod: 'mods', resourcepack: 'resource packs', shader: 'shaders', datapack: 'datapacks' };
let current = null;
let kind = 'mod';
let world = null;
let installedMods = [];
let installedIds = new Set();
let updates = {}; // file name -> update info from Modrinth
let searchTimer = null;

const ctx = () => ({ id: current.id, kind, world: kind === 'datapack' ? world : null });
const snap = () => ({ id: current.id, kind, world });
const stale = (x) => !current || x.id !== current.id || x.kind !== kind || (kind === 'datapack' && x.world !== world);

function icon(url) {
  return url ? el('img', { className: 'icon', src: url, loading: 'lazy' }) : el('div', { className: 'icon' });
}

function showSub(name) {
  document.querySelectorAll('.sub').forEach((b) => b.classList.toggle('active', b.dataset.sub === name));
  const settings = name === 'isettings';
  $('#sub-mods').classList.toggle('active', !settings);
  $('#sub-isettings').classList.toggle('active', settings);
  if (!settings) { kind = name; loadKind(); }
}
document.querySelectorAll('.sub').forEach((b) => (b.onclick = () => showSub(b.dataset.sub)));

async function openDetail(id) {
  if (layout() === 'modern') return openModern(id);
  try { current = await invoke('get_instance', { id }); } catch (e) { setStatus(String(e), true); return; }
  names[current.id] = current.name;
  const loader = loaderLabel(current);
  $('#dName').textContent = current.name;
  $('#dChips').replaceChildren(
    el('span', { className: 'chip', textContent: current.mc_version }),
    el('span', { className: 'chip', textContent: loader }));
  $('#minMem').value = current.min_mem_mb;
  $('#maxMem').value = current.max_mem_mb;
  $('#jvmArgs').value = current.extra_jvm_args.join(' ');
  world = null;
  showTab('detail');
  updateButtons();
  showSub('mod');
}

async function loadKind() {
  contentFeed.hits = []; contentFeed.loaded = false;
  installedMods = [];
  installedIds = new Set();
  updates = {};
  $('#modSearch').value = '';
  $('#installedSearch').value = '';
  renderInstalled();
  renderResults();

  const label = KINDS[kind];
  $('#modSearch').placeholder = t('Search {0} on Modrinth…', [tr(label)]);
  $('#installedSearch').placeholder = t('Search installed {0}…', [tr(label)]);
  $('#worldBar').style.display = kind === 'datapack' ? 'block' : 'none';

  let note = '';
  if (kind === 'mod' && current.loader === 'vanilla') note = 'Mods need a mod loader. Create a new instance with Fabric, Quilt, Forge or NeoForge.';
  if (!note && kind === 'datapack' && !(await loadWorlds())) note = 'No worlds yet. Start the game once and create a world, then add datapacks here.';
  $('#modsNote').textContent = tr(note);
  $('#modsNote').style.display = note ? 'block' : 'none';
  $('#modsCols').style.display = note ? 'none' : 'grid';
  if (note) return;

  await loadInstalled();
  searchContent();
  checkUpdates();
}

async function loadWorlds() {
  let list = [];
  try { list = await invoke('list_worlds', { id: current.id }); } catch (e) { setStatus(String(e), true); }
  $('#worldSelect').replaceChildren(...list.map((w) => el('option', { value: w, textContent: w })));
  if (!list.length) { world = null; return false; }
  if (!list.includes(world)) world = list[0];
  $('#worldSelect').value = world;
  return true;
}
$('#worldSelect').onchange = () => {
  world = $('#worldSelect').value;
  updates = {};
  loadInstalled().then(checkUpdates);
};

async function loadInstalled() {
  const s = snap();
  let list = [];
  try { list = await invoke('list_mods', ctx()); } catch (e) { setStatus(String(e), true); }
  if (stale(s)) return;
  installedMods = list;
  installedIds = new Set(list.map((m) => m.project_id).filter(Boolean));
  renderInstalled();
  renderResults();
}

// Asks Modrinth (by file hash) which files have a newer version. Failing quietly is fine, e.g. when offline.
async function checkUpdates() {
  const s = snap();
  let list = [];
  try { list = await invoke('check_updates', ctx()); } catch (e) { return; }
  if (stale(s)) return;
  updates = {};
  for (const u of list) updates[u.filename] = u;
  renderInstalled();
}

function modName(m) {
  return m.title || m.filename.replace(/\.(jar|zip)(\.disabled)?$/, '');
}

const hasUpdate = (m) => updates[m.filename] && !updates[m.filename].up_to_date;

function renderInstalled() {
  const q = $('#installedSearch').value.trim().toLowerCase();
  const box = $('#installed');
  box.replaceChildren();
  const shown = installedMods.filter((m) => !q || modName(m).toLowerCase().includes(q) || m.filename.toLowerCase().includes(q));
  if (!installedMods.length) box.append(el('p', { className: 'note', textContent: 'Nothing installed yet.' }));
  else if (!shown.length) box.append(el('p', { className: 'note', textContent: 'No matches.' }));
  for (const m of shown) {
    const name = modName(m);
    const info = updates[m.filename];
    const actions = [];
    if (hasUpdate(m)) actions.push(el('button', { className: 'primary small', textContent: 'Update', title: 'Update to ' + info.version_number, onclick: () => updateOne(m, info) }));
    if (m.project_id || info) actions.push(el('button', { className: 'del-btn', textContent: '⋯', title: 'Choose version', onclick: () => openVersions(m) }));
    box.append(el('div', { className: 'item' + (m.enabled ? '' : ' off') },
      icon(m.icon_url),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: name }),
        el('div', { className: 'd', textContent: m.dependency ? 'dependency' : m.filename })),
      ...actions,
      el('label', { className: 'switch', title: m.enabled ? 'Disable' : 'Enable' },
        el('input', { type: 'checkbox', checked: m.enabled, onchange: (e) => toggleMod(m.filename, e.target.checked) }),
        el('span', { className: 'slider' })),
      el('button', { className: 'del-btn', textContent: '✕', title: 'Remove', onclick: () => removeMod(m, name) })));
  }
  const n = installedMods.filter(hasUpdate).length;
  $('#updateAll').style.display = n ? 'inline-block' : 'none';
  $('#updateAll').textContent = t('Update all ({0})', [n]);
}
$('#installedSearch').oninput = renderInstalled;

async function setVersion(m, versionId, base = ctx()) {
  try {
    await invoke('set_version', { ...base, filename: m.filename, versionId });
    return true;
  } catch (e) {
    setStatus(t('{0}: {1}', [modName(m), e]), true);
    return false;
  }
}

async function updateOne(m, info) {
  setStatus(t('Updating {0}…', [modName(m)]));
  if (await setVersion(m, info.version_id)) setStatus(t('Updated {0} to {1}', [modName(m), info.version_number]));
  await loadInstalled();
  checkUpdates();
}

$('#updateAll').onclick = async () => {
  const base = ctx();
  const todo = installedMods.filter(hasUpdate).map((m) => ({ m, info: updates[m.filename] }));
  $('#updateAll').disabled = true;
  let done = 0;
  for (const { m, info } of todo) {
    setStatus(t('Updating {0}/{1}: {2}', [done + 1, todo.length, modName(m)]));
    if (await setVersion(m, info.version_id, base)) done++;
  }
  setStatus(t('Updated {0} of {1}', [done, todo.length]));
  $('#updateAll').disabled = false;
  await loadInstalled();
  checkUpdates();
};

async function openVersions(m) {
  const info = updates[m.filename];
  const projectId = m.project_id || (info && info.project_id);
  if (!projectId) return;
  const base = ctx();
  $('#versionTitle').textContent = t('{0} – versions', [modName(m)]);
  const box = $('#versionList');
  box.replaceChildren(el('p', { className: 'note', textContent: 'Loading…' }));
  $('#versionDialog').showModal();
  let versions = [];
  try {
    versions = await invoke('list_versions', { id: base.id, kind: base.kind, projectId });
  } catch (e) {
    box.replaceChildren(el('p', { className: 'note', textContent: String(e) }));
    return;
  }
  if (!versions.length) { box.replaceChildren(el('p', { className: 'note', textContent: 'No compatible versions.' })); return; }
  const currentId = m.version_id || (info && info.up_to_date ? info.version_id : null);
  box.replaceChildren(...versions.map((v) => {
    const isCurrent = v.id === currentId;
    return el('div', { className: 'item' },
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: v.version_number }),
        el('div', { className: 'd', textContent: `${v.version_type} · ${v.date_published.slice(0, 10)}` })),
      el('button', {
        className: 'primary small', textContent: isCurrent ? 'Current' : 'Install', disabled: isCurrent,
        onclick: async () => {
          $('#versionDialog').close();
          setStatus(t('Installing {0} {1}…', [modName(m), v.version_number]));
          if (await setVersion(m, v.id, base)) setStatus(t('{0} is now {1}', [modName(m), v.version_number]));
          if (!stale(base)) { await loadInstalled(); checkUpdates(); }
        },
      }));
  }));
}
$('#versionClose').onclick = () => $('#versionDialog').close();

const contentFeed = createFeed({
  fetchPage: (page) => invoke('search_mods_page', { id: current.id, kind, query: $('#modSearch').value.trim(), offset: (page - 1) * PAGE }),
  render: (f, from) => renderResults(from),
});

function searchContent() {
  $('#results').scrollTop = 0;
  return contentFeed.reset();
}

// Installs run one after another. Keys look like "<instance>:<kind>:<world>:<project>".
const installQueue = [];
const queuedKeys = new Set(); // waiting or running
let runningKey = null;
let installing = false;

const hitKey = (h) => `${current.id}:${kind}:${kind === 'datapack' ? world : ''}:${h.project_id}`;

function renderResults(from = 0) {
  const f = contentFeed;
  const box = $('#results');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#modPager').replaceChildren(); return; }
  f.begin(box, from);
  if (f.loaded && !f.hits.length) box.append(noteEl('Nothing found.'));
  for (const h of f.hits.slice(from)) {
    const key = hitKey(h);
    let label = 'Install';
    if (installedIds.has(h.project_id)) label = 'Installed';
    else if (key === runningKey) label = 'Installing…';
    else if (queuedKeys.has(key)) label = 'Queued';
    const btn = el('button', { className: 'primary small', textContent: label, disabled: label !== 'Install' });
    btn.onclick = () => installMod(h);
    box.append(el('div', { className: 'item' },
      icon(h.icon_url),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: h.title }),
        el('div', { className: 'd', textContent: h.description })),
      ...(favKindOk(ctx().kind) ? [favStar(h, ctx().kind)] : []),
      btn));
  }
  f.finish(box, $('#modPager'));
}

function installMod(hit) {
  const key = hitKey(hit);
  if (queuedKeys.has(key)) return;
  queuedKeys.add(key);
  installQueue.push({ key, ...ctx(), hit });
  renderResults();
  processQueue();
}

async function processQueue() {
  if (installing) return;
  installing = true;
  while (installQueue.length) {
    const item = installQueue.shift();
    runningKey = item.key;
    const waiting = installQueue.length ? t(' ({0} more queued)', [installQueue.length]) : '';
    setStatus(t('Installing {0}…{1}', [item.hit.title, waiting]));
    if (current && !stale(item)) renderResults();
    try {
      const added = await invoke('install_mod', { id: item.id, kind: item.kind, world: item.world, projectId: item.hit.project_id });
      setStatus(added.length ? 'Installed ' + added.map((m) => m.title).join(', ') : 'Already installed');
    } catch (e) {
      setStatus(t('{0}: {1}', [item.hit.title, e]), true);
    }
    runningKey = null;
    queuedKeys.delete(item.key);
    if (current && !stale(item)) await loadInstalled();
  }
  installing = false;
}

async function toggleMod(filename, enabled) {
  const info = updates[filename];
  if (info) {
    // the file name changes (.disabled), keep its update info
    const base = filename.replace(/\.disabled$/, '');
    delete updates[filename];
    updates[enabled ? base : base + '.disabled'] = info;
  }
  try { await invoke('toggle_mod', { ...ctx(), filename, enabled }); } catch (e) { setStatus(String(e), true); }
  loadInstalled();
}

async function removeMod(m, name) {
  if (!(await confirmDialog(t('Remove "{0}"?', [name]), 'The file will be deleted from this instance.', 'Remove', 'delete'))) return;
  try { await invoke('remove_mod', { ...ctx(), filename: m.filename }); } catch (e) { setStatus(String(e), true); }
  delete updates[m.filename];
  loadInstalled();
}

$('#modSearch').oninput = () => {
  clearTimeout(searchTimer);
  searchTimer = setTimeout(searchContent, 350);
};
$('#back').onclick = () => { showTab('instances'); refresh(); };
$('#dPlay').onclick = () => toggleGame(current.id);
$('#saveSettings').onclick = async () => {
  try {
    current = await invoke('update_instance_settings', {
      id: current.id,
      minMemMb: Number($('#minMem').value),
      maxMemMb: Number($('#maxMem').value),
      jvmArgs: $('#jvmArgs').value,
    });
    setStatus('Settings saved');
  } catch (e) { setStatus(String(e), true); }
};
$('#openFolder').onclick = () => invoke('open_folder', { id: current.id }).catch((e) => setStatus(String(e), true));

// ---------- modpacks ----------
let importing = false;

function setImporting(value) {
  importing = value;
  $('#importPack').disabled = value;
  $('#browsePacks').disabled = value;
}

async function runImport(label, fn, { sync = true } = {}) {
  if (importing) return;
  setImporting(true);
  setStatus(label);
  try {
    const inst = await fn();
    setStatus(t('Created "{0}"', [inst.name]));
    if (sync && inst && inst.id) await offerInstanceSync(inst);
  } catch (e) {
    setStatus(String(e), true);
  }
  if (!anyStarting()) $('#bar').style.display = 'none';
  setImporting(false);
  refresh();
}

async function importMrpackFile() {
  let path = null;
  try {
    path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Modrinth modpack', extensions: ['mrpack'] }] });
  } catch (e) { setStatus(String(e), true); return; }
  if (path) runImport('Importing modpack…', () => invoke('import_modpack', { path }));
}

$('#importPack').onclick = () => {
  $('#impChoice').style.display = 'grid';
  $('#impLaunchers').style.display = 'none';
  $('#impBack').style.display = 'none';
  $('#importDialog').showModal();
};
$('#impClose').onclick = () => $('#importDialog').close();
$('#impFile').onclick = () => { $('#importDialog').close(); importMrpackFile(); };
$('#impBack').onclick = () => $('#importPack').onclick();
let impExtra = null; // a launcher folder the user picked

async function showLaunchers() {
  $('#impChoice').style.display = 'none';
  $('#impLaunchers').style.display = 'block';
  $('#impBack').style.display = 'inline-block';
  const box = $('#impList');
  box.replaceChildren(el('p', { className: 'note', textContent: 'Looking for other launchers…' }));
  let launchers = [];
  try { launchers = await invoke('detect_launchers', { extra: impExtra }); } catch (e) { box.replaceChildren(el('p', { className: 'note', textContent: String(e) })); return; }
  box.replaceChildren();
  // launchers without instances stay hidden (except folders the user picked); "Why?" explains them
  const shown = launchers.filter((l) => l.instances.length || l.custom);
  const hidden = launchers.filter((l) => !l.instances.length && !l.custom && l.note);
  if (!shown.length) box.append(el('p', { className: 'note', textContent: 'No other launcher with instances was found. Use a .mrpack file, or choose the folder of your launcher below.' }));
  for (const l of shown) {
    box.append(el('h4', { className: 'imp-h', textContent: `${l.name} (${l.instances.length})` }));
    if (!l.instances.length && l.note) box.append(el('p', { className: 'note', textContent: l.note }));
    for (const i of l.instances) {
      const loader = i.loader === 'vanilla' ? 'Vanilla' : `${LOADER_NAMES[i.loader] || i.loader}${i.loader_version ? ' ' + i.loader_version : ''}`;
      box.append(el('div', { className: 'item' },
        el('div', { className: 'icon home-icon', style: coverStyle(i.name), textContent: (i.name[0] || '?').toUpperCase() }),
        el('div', { className: 'grow' },
          el('div', { className: 't', textContent: i.name }),
          el('div', { className: 'd', textContent: `${i.mc_version} · ${loader}` })),
        el('button', {
          className: 'primary small', textContent: 'Import',
          onclick: () => {
            $('#importDialog').close();
            runImport(t('Copying {0}… this can take a while', [i.name]), () => invoke('import_external', { launcher: l.name, gameDir: i.game_dir, extra: impExtra }), { sync: false });
          },
        })));
    }
  }
  if (hidden.length) {
    const details = el('div', { className: 'note', style: 'display:none;margin-top:8px' }, ...hidden.map((l) => el('div', { textContent: `${l.name}: ${l.note}` })));
    box.append(el('button', { className: 'link', style: 'margin-top:10px', textContent: 'Why is a launcher missing?', onclick: () => { details.style.display = details.style.display === 'none' ? 'block' : 'none'; } }), details);
  }
  box.append(el('div', { style: 'margin-top:14px' },
    el('button', {
      className: 'm-btn', textContent: 'Choose a launcher folder…',
      title: 'For launchers installed in a custom place: the data folder of the Modrinth App, the Prism/MultiMC folder or the CurseForge instances folder',
      onclick: async () => {
        let dir = null;
        try { dir = await window.__TAURI__.dialog.open({ directory: true, multiple: false }); } catch (e) { setStatus(String(e), true); return; }
        if (dir) { impExtra = dir; showLaunchers(); }
      },
    })));
}
$('#impLauncher').onclick = showLaunchers;

let packTimer = null;
const packFeed = createFeed({
  fetchPage: (page) => invoke('search_modpacks_page', { query: $('#packSearch').value.trim(), offset: (page - 1) * PAGE }),
  render: (f, from) => renderPacks(f, from),
});

function searchPacks() {
  $('#packResults').replaceChildren(noteEl('Searching…'));
  $('#packResults').scrollTop = 0;
  return packFeed.reset();
}

function renderPacks(f, from = 0) {
  const box = $('#packResults');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#packPager').replaceChildren(); return; }
  f.begin(box, from);
  if (!f.hits.length) { box.append(noteEl('No modpacks found.')); $('#packPager').replaceChildren(); return; }
  box.append(...f.hits.slice(from).map((h) => el('div', { className: 'item' },
    icon(h.icon_url),
    el('div', { className: 'grow' },
      el('div', { className: 't', textContent: h.title }),
      el('div', { className: 'd', textContent: h.description })),
    el('button', {
      className: 'primary small', textContent: 'Install',
      onclick: () => {
        $('#packDialog').close();
        runImport(t('Downloading {0}…', [h.title]), () => invoke('install_modpack', { projectId: h.project_id }));
      },
    }))));
  f.finish(box, $('#packPager'));
}
$('#browsePacks').onclick = () => {
  if (layout() === 'modern') { showTab('discover'); setDiscoverType('modpack'); return; }
  $('#packDialog').showModal();
  searchPacks();
};
$('#packClose').onclick = () => $('#packDialog').close();
$('#packSearch').oninput = () => {
  clearTimeout(packTimer);
  packTimer = setTimeout(searchPacks, 350);
};

listen('import-progress', (e) => {
  const { done, total } = e.payload;
  $('#bar').style.display = 'block';
  $('#bar div').style.width = (total ? (done / total) * 100 : 0) + '%';
  setStatus(t('Downloading modpack files {0} / {1}', [done, total]));
});

// ---------- layout: modern / classic ----------
function layout() {
  return S.data.instancePage.layout === 'classic' ? 'classic' : 'modern';
}

document.querySelectorAll('.stab').forEach((b) => (b.onclick = () => showSettingsTab(b.dataset.set)));

// Memory fields: the number is shown in MB or GB (dropdown). The setting itself is always MB.
function memStep(id) {
  const gb = $('#' + id + 'U').value === 'GB';
  $('#' + id).step = gb ? '0.25' : '256';
  $('#' + id).min = gb ? '0.25' : '256';
}
function setMemField(id, mb) {
  const gb = mb >= 1024 && mb % 256 === 0;
  $('#' + id + 'U').value = gb ? 'GB' : 'MB';
  $('#' + id).value = gb ? mb / 1024 : mb;
  memStep(id);
}
function memFieldMb(id) {
  const v = Number($('#' + id).value);
  return Math.round($('#' + id + 'U').value === 'GB' ? v * 1024 : v);
}
function bindMemUnit(id) {
  $('#' + id + 'U').onchange = (e) => {
    const mb = memFieldMb(id);
    $('#' + id).value = e.target.value === 'GB' ? Math.round(mb / 256) / 4 : mb;
    memStep(id);
  };
}
bindMemUnit('gMin');
bindMemUnit('gMax');

async function loadGeneral() {
  try {
    const st = await invoke('get_settings');
    setMemField('gMin', st.default_min_mem_mb);
    setMemField('gMax', st.default_max_mem_mb);
    $('#gJava').value = st.java_path || '';
  } catch (e) { setStatus(String(e), true); }
  loadNyxModState();
}

async function loadNyxModState() {
  try {
    const st = await invoke('nyx_mod_status');
    $('#gNyxAuto').checked = !!st.auto;
    $('#nyxModState').textContent = `Bundled version: ${st.version}`;
  } catch (e) { setStatus(String(e), true); }
}

$('#gNyxAuto').onchange = async (e) => {
  try { await invoke('nyx_mod_set_auto', { enabled: e.target.checked }); }
  catch (err) { setStatus(String(err), true); }
};

$('#gNyxAddAll').onclick = async () => {
  try {
    setStatus('Adding Nyx-Mod to your Fabric instances…');
    const report = await invoke('nyx_mod_add_all');
    setStatus(nyxModSummary(report), report.failed.length > 0);
  } catch (e) { setStatus(String(e), true); }
};

// One line for the status bar: how many instances got the mod, which were skipped and what failed.
function nyxModSummary(r) {
  const parts = [`Nyx-Mod added to ${r.added.length} instance(s)`];
  if (r.skipped.length) parts.push(`${r.skipped.length} skipped (not Fabric with Minecraft 26.3)`);
  if (r.failed.length) parts.push(`failed: ${r.failed.map(([name, err]) => `${name} (${err})`).join(', ')}`);
  return parts.join('. ');
}

$('#gJavaBrowse').onclick = async () => {
  const filters = navigator.userAgent.includes('Windows') ? [{ name: 'Java', extensions: ['exe'] }] : undefined;
  try {
    const path = await window.__TAURI__.dialog.open({ multiple: false, filters });
    if (path) $('#gJava').value = path;
  } catch (e) { setStatus(String(e), true); }
};

$('#gSave').onclick = async () => {
  try {
    await invoke('save_settings', {
      defaultMinMemMb: memFieldMb('gMin'),
      defaultMaxMemMb: memFieldMb('gMax'),
      javaPath: $('#gJava').value.trim() || null,
    });
    setStatus('Settings saved');
  } catch (e) { setStatus(String(e), true); }
};

// ---------- modern instance page (like the Modrinth app) ----------
const M = { inst: null, filter: 'all', world: null, items: [], updates: {}, selected: new Set(), loadId: 0 };
const M_KINDS = ['mod', 'resourcepack', 'shader'];
const KIND_LABEL = { mod: 'Mod', resourcepack: 'Resource pack', shader: 'Shader', datapack: 'Datapack' };
const mKey = (m) => `${m.kind}:${m.filename}`;
const mName = (m) => m.title || m.filename.replace(/\.(jar|zip)(\.disabled)?$/, '');
const mBase = (kind) => ({ id: M.inst.id, kind, world: kind === 'datapack' ? M.world : null });
const mHasUpdate = (m) => M.updates[mKey(m)] && !M.updates[mKey(m)].up_to_date;

function svg(d) {
  const s = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  s.setAttribute('viewBox', '0 0 24 24');
  const p = document.createElementNS('http://www.w3.org/2000/svg', 'path');
  p.setAttribute('d', d);
  s.append(p);
  return s;
}
const ICON_TRASH = 'M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14M10 11v5M14 11v5';
const ICON_SWAP = 'M7 4v16M7 4L3 8M7 4l4 4M17 20V4M17 20l-4-4M17 20l4-4';

function fmtPlaytime(secs) {
  if (!secs) return null;
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  return h ? `${h}h ${m}m` : `${Math.max(m, 1)}m`;
}

function renderMHeader() {
  const i = M.inst;
  const loader = loaderLabel(i);
  $('#mIcon').style.cssText = coverCss(i.id);
  $('#mIcon').textContent = icons[i.id] ? '' : (i.name[0] || '?').toUpperCase();
  $('#mName').textContent = i.name;
  $('#mCrumb').textContent = i.name;
  const meta = [el('span', { textContent: t('{0} · Minecraft {1}', [loader, i.mc_version]) })];
  const played = fmtPlaytime(i.played_secs);
  if (played) meta.push(el('span', { textContent: t('Played {0}', [played]) }));
  if (i.last_played) meta.push(el('span', { textContent: t('Last played {0}', [new Date(i.last_played * 1000).toLocaleDateString(locale())]) }));
  $('#mMeta').replaceChildren(...meta);
  decorateMHeader(i);
  updateButtons();
}

async function refreshMHeader() {
  if (!M.inst || !$('#tab-mdetail').classList.contains('active')) return;
  try {
    M.inst = await invoke('get_instance', { id: M.inst.id });
    current = M.inst;
    renderMHeader();
    fillOptions();
  } catch (e) { /* ignore */ }
}

async function openModern(id) {
  let inst;
  try { inst = await invoke('get_instance', { id }); } catch (e) { setStatus(String(e), true); return; }
  M.inst = inst;
  current = inst;
  names[inst.id] = inst.name;
  M.world = null;
  M.items = [];
  M.updates = {};
  M.selected.clear();
  $('#mSearch').value = '';
  MW.token++; MW.groups = [];
  renderMHeader();
  fillOptions();
  showTab('mdetail');
  applyInstanceTabs();
  setMTab(defaultMTab());
  setMFilter('all');
  checkPackUpdate();
}

// --- tabs
let logTimer = null;
let activeMTab = 'content';

function setMTab(name) {
  if (!visibleMTabs().includes(name)) name = defaultMTab();
  document.querySelectorAll('.m-tab').forEach((b) => b.classList.toggle('active', b.dataset.mtab === name));
  document.querySelectorAll('.m-pane').forEach((p) => p.classList.toggle('active', p.id === 'm-' + name));
  activeMTab = name;
  stopLogs();
  if (name === 'worlds') loadWorldsTab();
  if (name === 'files') loadFilesTab('');
  if (name === 'screenshots') loadScreenshots();
  if (name === 'options') fillOptions();
  if (name === 'logs') {
    pollLog();
    logTimer = setInterval(pollLog, 1500);
  }
}
document.querySelectorAll('.m-tab').forEach((b) => (b.onclick = () => setMTab(b.dataset.mtab)));
$('#mBack').onclick = () => { showTab('instances'); refresh(); };
$('#mPlay').onclick = () => toggleGame(M.inst.id);

function stopLogs() {
  if (logTimer) clearInterval(logTimer);
  logTimer = null;
}

async function pollLog() {
  if (!M.inst) return;
  let text = '';
  try { text = await invoke('read_log', { id: M.inst.id }); } catch (e) { return; }
  const pre = $('#mLog');
  if (pre.dataset.text === text) return;
  const atBottom = pre.scrollHeight - pre.scrollTop - pre.clientHeight < 40;
  pre.dataset.text = text;
  pre.textContent = text || tr('No log yet. Start the game and its output shows up here.');
  if (atBottom || !text) pre.scrollTop = pre.scrollHeight;
}
$('#mDiag').onclick = async () => {
  if (!M.inst) return;
  const stamp = new Date().toISOString().slice(0, 10);
  const safe = M.inst.name.replace(/[^\w.-]+/g, '_').slice(0, 40) || 'instance';
  let path = null;
  try { path = await window.__TAURI__.dialog.save({ defaultPath: `nyx-diagnostics-${safe}-${stamp}.zip`, filters: [{ name: 'ZIP', extensions: ['zip'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try { await invoke('export_diagnostics', { id: M.inst.id, path }); setStatus('Diagnostics package saved'); } catch (e) { setStatus(String(e), true); }
};
$('#mLogCopy').onclick = () => navigator.clipboard.writeText($('#mLog').dataset.text || '').then(() => setStatus('Log copied'));

// --- content list
function setMFilter(f) {
  M.filter = f;
  M.selected.clear();
  document.querySelectorAll('#mChips .m-chip').forEach((c) => c.classList.toggle('active', c.dataset.f === f));
  $('#mWorld').style.display = f === 'datapack' ? 'inline-block' : 'none';
  loadContent({ check: true });
  mwSchedule();
}
document.querySelectorAll('#mChips .m-chip').forEach((c) => (c.onclick = () => setMFilter(c.dataset.f)));

async function fillWorlds(select, current) {
  let list = [];
  try { list = await invoke('list_worlds', { id: M.inst.id }); } catch (e) { setStatus(String(e), true); }
  select.replaceChildren(...list.map((w) => el('option', { value: w, textContent: w })));
  if (!list.length) return null;
  const chosen = list.includes(current) ? current : list[0];
  select.value = chosen;
  return chosen;
}

async function loadContent({ check }) {
  const token = ++M.loadId;
  loadModProfiles();
  if (M.filter === 'datapack') {
    M.world = await fillWorlds($('#mWorld'), M.world);
    if (token !== M.loadId) return;
    if (!M.world) {
      M.items = [];
      renderMRows('No worlds yet. Start the game once and create a world, then add datapacks.');
      return;
    }
  }
  const kinds = M.filter === 'all' ? M_KINDS : [M.filter];
  const lists = await Promise.all(kinds.map((k) =>
    invoke('list_mods', mBase(k)).then((l) => l.map((m) => ({ ...m, kind: k }))).catch((e) => { setStatus(String(e), true); return []; })));
  if (token !== M.loadId) return;
  M.items = lists.flat().sort((a, b) => mName(a).toLowerCase().localeCompare(mName(b).toLowerCase()));
  renderMRows();
  renderMWeb(); // what is installed now decides the buttons of the Modrinth results
  if (check) checkMUpdates(token);
}
$('#mWorld').onchange = () => { M.world = $('#mWorld').value; M.selected.clear(); loadContent({ check: true }); };

// Asks Modrinth (by file hash) which files have a newer version. Failing quietly is fine, e.g. when offline.
async function checkMUpdates(token) {
  const kinds = [...new Set(M.items.map((m) => m.kind))];
  const results = await Promise.all(kinds.map((k) =>
    invoke('check_updates', mBase(k)).then((l) => l.map((u) => ({ ...u, kind: k }))).catch(() => [])));
  if (token !== M.loadId) return;
  M.updates = {};
  for (const u of results.flat()) M.updates[`${u.kind}:${u.filename}`] = u;
  renderMRows();
}

function mShown() {
  const q = $('#mSearch').value.trim().toLowerCase();
  return M.items.filter((m) => !q || mName(m).toLowerCase().includes(q) || m.filename.toLowerCase().includes(q));
}
$('#mSearch').oninput = () => { renderMRows(); mwSchedule(); };

const M_COLS = {
  version: { label: 'Version' },
  file: { label: 'File' },
  type: { label: 'Type' },
};
const mCols = () => (S.data.instancePage.contentColumns || []).filter((c) => M_COLS[c]);

function renderMHead() {
  const cols = mCols();
  // The actions column has a fixed width, so the other columns line up from row to row
  // (with "auto" every row got its own width, depending on whether it has an Update button).
  const actionsW = M.items.some(mHasUpdate) ? 300 : 196;
  $('#mTable').style.setProperty('--m-actions-w', actionsW + 'px');
  $('#mTable').style.setProperty('--m-cols', ['30px', 'minmax(0,2fr)', ...cols.map(() => 'minmax(0,1fr)'), 'var(--m-actions-w)'].join(' '));
  const all = el('input', { type: 'checkbox', id: 'mSelAll' });
  all.onchange = (e) => {
    for (const m of mShown()) {
      if (e.target.checked) M.selected.add(mKey(m)); else M.selected.delete(mKey(m));
    }
    renderMRows();
  };
  $('#mHead').replaceChildren(
    el('label', { className: 'm-check' }, all),
    el('div', { textContent: 'Name' }),
    ...cols.map((c) => el('div', { className: 'm-col-ver', textContent: M_COLS[c].label })),
    el('div', { textContent: 'Actions' }));
}

function renderMRows(emptyText) {
  const keys = new Set(M.items.map(mKey));
  for (const k of [...M.selected]) if (!keys.has(k)) M.selected.delete(k);
  const cols = mCols();
  renderMHead();
  const shown = mShown();
  const box = $('#mRows');
  box.replaceChildren();

  if (!shown.length) {
    const none = !M.items.length && !emptyText;
    box.append(el('div', { className: 'm-empty' },
      el('div', { textContent: emptyText || (M.items.length ? 'No matches.' : 'No content added yet.') }),
      ...(none ? [el('button', { className: 'primary', textContent: 'Add content', onclick: openAdd })] : [])));
  }
  for (const m of shown) {
    const key = mKey(m);
    const info = M.updates[key];
    const actions = [];
    if (mHasUpdate(m)) actions.push(el('button', { className: 'm-btn accent', textContent: 'Update', title: t('Update to {0}', [info.version_number]), onclick: () => mUpdateOne(m) }));
    if (m.project_id || info) actions.push(el('button', { className: 'm-icon-btn', title: 'Switch version', onclick: () => mOpenVersions(m) }, svg(ICON_SWAP)));
    if (m.project_id && favKindOk(m.kind)) actions.push(favStar({ project_id: m.project_id, title: mName(m), icon_url: m.icon_url, slug: '' }, m.kind));
    actions.push(el('label', { className: 'switch', title: m.enabled ? 'Disable' : 'Enable' },
      el('input', { type: 'checkbox', checked: m.enabled, onchange: (e) => mToggle(m, e.target.checked) }),
      el('span', { className: 'slider' })));
    actions.push(el('button', { className: 'm-icon-btn del', title: 'Remove', onclick: () => mRemove(m) }, svg(ICON_TRASH)));

    const withFile = cols.includes('file');
    const cell = {
      version: () => el('div', { className: 'm-col-ver' },
        el('div', { className: 't', textContent: m.version_number || (withFile ? '–' : m.filename) }),
        el('div', { className: 'd', textContent: withFile ? '' : m.filename })),
      file: () => el('div', { className: 'm-col-ver' }, el('div', { className: 't', textContent: m.filename, title: m.filename })),
      type: () => el('div', { className: 'm-col-ver' }, el('div', { className: 't', textContent: KIND_LABEL[m.kind] })),
    };
    box.append(el('div', { className: 'm-row' + (m.enabled ? '' : ' off') },
      el('label', { className: 'm-check' },
        el('input', { type: 'checkbox', checked: M.selected.has(key), onchange: (e) => { if (e.target.checked) M.selected.add(key); else M.selected.delete(key); updateMBulk(); } })),
      el('div', { className: 'm-name' },
        icon(m.icon_url),
        el('div', { className: 'grow' },
          el('div', { className: 't', textContent: mName(m) }),
          el('div', { className: 'd', textContent: m.dependency ? 'Dependency' : (cols.includes('type') ? '' : KIND_LABEL[m.kind]) }))),
      ...cols.map((c) => cell[c]()),
      el('div', { className: 'm-actions' }, ...actions)));
  }

  const n = M.items.filter(mHasUpdate).length;
  $('#mUpdateAll').style.display = n ? 'inline-block' : 'none';
  $('#mUpdateAll').textContent = t('Update all ({0})', [n]);
  updateMBulk();
}

function updateMBulk() {
  const sel = M.items.filter((m) => M.selected.has(mKey(m)));
  $('#mBulk').classList.toggle('show', sel.length > 0);
  $('#mBulkText').textContent = t('{0} selected', [sel.length]);
  $('#mBulkUpdate').style.display = sel.some(mHasUpdate) ? 'inline-block' : 'none';
  const shown = mShown();
  $('#mSelAll').checked = shown.length > 0 && shown.every((m) => M.selected.has(mKey(m)));
}


async function mToggle(m, enabled) {
  const old = mKey(m);
  const info = M.updates[old];
  if (info) {
    // the file name changes (.disabled), keep its update info
    const base = m.filename.replace(/\.disabled$/, '');
    delete M.updates[old];
    M.updates[`${m.kind}:${enabled ? base : base + '.disabled'}`] = info;
  }
  M.selected.delete(old);
  try { await invoke('toggle_mod', { ...mBase(m.kind), filename: m.filename, enabled }); } catch (e) { setStatus(String(e), true); }
  loadContent({ check: false });
}

async function mRemove(m) {
  if (!(await confirmDialog(t('Remove "{0}"?', [mName(m)]), 'The file will be deleted from this instance.', 'Remove', 'delete'))) return;
  try { await invoke('remove_mod', { ...mBase(m.kind), filename: m.filename }); } catch (e) { setStatus(String(e), true); }
  delete M.updates[mKey(m)];
  loadContent({ check: false });
}

async function mSetVersion(m, versionId, base = mBase(m.kind)) {
  try {
    await invoke('set_version', { ...base, filename: m.filename, versionId });
    return true;
  } catch (e) {
    setStatus(t('{0}: {1}', [mName(m), e]), true);
    return false;
  }
}

async function mUpdateOne(m) {
  const info = M.updates[mKey(m)];
  setStatus(t('Updating {0}…', [mName(m)]));
  if (await mSetVersion(m, info.version_id)) setStatus(t('Updated {0} to {1}', [mName(m), info.version_number]));
  delete M.updates[mKey(m)];
  loadContent({ check: false });
}

async function mBulk(action) {
  const sel = M.items.filter((m) => M.selected.has(mKey(m)));
  if (!sel.length) return;
  if (action === 'remove' && !(await confirmDialog(t('Remove {0} item(s)?', [sel.length]), 'The files will be deleted from this instance.', 'Remove', 'delete'))) return;
  let n = 0;
  for (const m of sel) {
    setStatus(`${n + 1} / ${sel.length}: ${mName(m)}`);
    const base = mBase(m.kind);
    try {
      if (action === 'remove') await invoke('remove_mod', { ...base, filename: m.filename });
      else if (action === 'enable' && !m.enabled) await invoke('toggle_mod', { ...base, filename: m.filename, enabled: true });
      else if (action === 'disable' && m.enabled) await invoke('toggle_mod', { ...base, filename: m.filename, enabled: false });
      else if (action === 'update' && mHasUpdate(m)) await invoke('set_version', { ...base, filename: m.filename, versionId: M.updates[mKey(m)].version_id });
    } catch (e) { setStatus(t('{0}: {1}', [mName(m), e]), true); }
    n++;
  }
  M.selected.clear();
  M.updates = {};
  await loadContent({ check: true });
}
$('#mBulkUpdate').onclick = () => mBulk('update');
$('#mBulkEnable').onclick = () => mBulk('enable');
$('#mBulkDisable').onclick = () => mBulk('disable');
$('#mBulkRemove').onclick = () => mBulk('remove');
$('#mBulkClear').onclick = () => { M.selected.clear(); renderMRows(); };

$('#mUpdateAll').onclick = async () => {
  M.selected = new Set(M.items.filter(mHasUpdate).map(mKey));
  await mBulk('update');
};

// --- mod profiles: saved sets of mods that are on ("PvP", "Building"); switching turns the others off
const MP = { data: null };

async function loadModProfiles() {
  const inst = M.inst;
  if (!inst) return;
  const show = inst.loader !== 'vanilla' && (M.filter === 'all' || M.filter === 'mod');
  $('#mProfiles').style.display = show ? '' : 'none';
  if (!show) return;
  let data;
  try { data = await invoke('mod_profiles', { id: inst.id }); } catch (e) { return; }
  if (!M.inst || M.inst.id !== inst.id) return;
  MP.data = data;
  renderModProfiles();
}

function renderModProfiles() {
  const d = MP.data || { active: null, dirty: false, profiles: [] };
  const sel = $('#mProfile');
  sel.replaceChildren(
    el('option', { value: '', textContent: tr(d.profiles.length ? 'No profile' : 'Mod profiles') }),
    ...d.profiles.map((p) => el('option', { value: p.name, textContent: `${p.name} (${p.count})${d.active === p.name && d.dirty ? ` · ${tr('changed')}` : ''}` })),
    el('option', { value: '\u0000new', textContent: tr('+ Save the mods that are on as a new profile…') }));
  sel.value = d.active || '';
  $('#mProfileSave').style.display = d.active ? '' : 'none';
  $('#mProfileSave').disabled = !d.dirty;
  $('#mProfileDel').style.display = d.active ? '' : 'none';
}

async function mpRun(command, args, done) {
  try {
    const r = await invoke(command, { id: M.inst.id, ...args });
    MP.data = r;
    if (done) done(r);
  } catch (e) { setStatus(String(e), true); }
  renderModProfiles();
  loadContent({ check: false });
}

$('#mProfile').onchange = async () => {
  const value = $('#mProfile').value;
  const d = MP.data || { active: null, dirty: false };
  if (value === '\u0000new') {
    const name = await promptDialog('New mod profile', '');
    renderModProfiles();
    if (name) await mpRun('mod_profile_save', { name }, () => setStatus(t('Saved profile "{0}"', [name])));
    return;
  }
  if (!value || value === d.active) { renderModProfiles(); return; }
  if (d.active && d.dirty
    && !(await confirmDialog('Switch the mod profile?', t('You switched mods on or off since you chose "{0}". Those changes are not saved in the profile. Use "Update profile" first to keep them.', [d.active]), 'Switch'))) {
    renderModProfiles();
    return;
  }
  await mpRun('mod_profile_apply', { name: value }, (r) => {
    toast(t('Profile "{0}": {1} mods turned on, {2} turned off', [value, r.enabled, r.disabled]));
    if (r.missing.length) setStatus(t('{0} mods of this profile are not in the instance any more: {1}', [r.missing.length, r.missing.join(', ')]), true);
  });
};
$('#mProfileSave').onclick = () => mpRun('mod_profile_save', { name: MP.data.active }, () => setStatus(t('Updated profile "{0}"', [MP.data.active])));
$('#mProfileDel').onclick = async () => {
  const name = MP.data && MP.data.active;
  if (!name || !(await confirmDialog('Delete mod profile', t('Delete the profile "{0}"? The mods themselves stay.', [name]), 'Delete'))) return;
  await mpRun('mod_profile_delete', { name });
};

// --- Modrinth results under the installed list: what you type in the search box is also searched on Modrinth
const MW = { timer: null, token: 0, groups: [], q: '', loading: false };
const MW_LABELS = { mod: 'Mods on Modrinth', resourcepack: 'Resource packs on Modrinth', shader: 'Shaders on Modrinth' };

// Mods and resource packs for "All"; one kind for its own chip. Datapacks need a world, they stay in "Add content".
function mwKinds() {
  const loaderOk = M.inst && M.inst.loader !== 'vanilla';
  if (M.filter === 'datapack') return [];
  if (M.filter === 'all') return loaderOk ? ['mod', 'resourcepack'] : ['resourcepack'];
  if (M.filter === 'mod' && !loaderOk) return [];
  return [M.filter];
}

function mwSchedule() {
  clearTimeout(MW.timer);
  const q = $('#mSearch').value.trim();
  MW.token++;
  if (q.length < 2 || !M.inst || !mwKinds().length) { MW.groups = []; MW.loading = false; renderMWeb(); return; }
  MW.loading = true;
  renderMWeb();
  MW.timer = setTimeout(() => mwSearch(q), 450);
}

async function mwSearch(q) {
  const inst = M.inst;
  const token = ++MW.token;
  MW.q = q;
  const groups = await Promise.all(mwKinds().map((kind) =>
    invoke('search_mods_page', { id: inst.id, kind, query: q, offset: 0 })
      .then((r) => ({ kind, hits: r.hits.slice(0, 6) }))
      .catch((e) => ({ kind, hits: [], error: String(e) }))));
  if (token !== MW.token || !M.inst || M.inst.id !== inst.id) return;
  MW.loading = false;
  MW.groups = groups;
  renderMWeb();
}

function mwInstall(h, kind) {
  const key = `${M.inst.id}:${kind}::${h.project_id}`;
  if (BQ.keys.has(key)) return;
  BQ.keys.add(key);
  BQ.queue.push({ key, id: M.inst.id, kind, world: null, hit: h });
  renderMWeb();
  bProcess();
}

function renderMWeb() {
  const box = $('#mWeb');
  if (!box) return;
  if (!MW.loading && !MW.groups.length) { box.replaceChildren(); return; }
  if (MW.loading) { box.replaceChildren(noteEl('Searching Modrinth…')); return; }
  const have = new Set(M.items.map((m) => `${m.kind}:${m.project_id}`));
  box.replaceChildren(...MW.groups.map(({ kind, hits, error }) => el('div', { className: 'm-web-group' },
    el('h4', { className: 'imp-h', textContent: MW_LABELS[kind] || kind }),
    ...(error ? [noteEl(error)] : hits.length ? [] : [noteEl('Nothing found.')]),
    ...hits.map((h) => {
      const key = `${M.inst.id}:${kind}::${h.project_id}`;
      let label = 'Install';
      if (have.has(`${kind}:${h.project_id}`)) label = 'Installed';
      else if (key === BQ.running) label = 'Installing…';
      else if (BQ.keys.has(key)) label = 'Queued';
      const btn = el('button', { className: 'primary small', textContent: label, disabled: label !== 'Install', onclick: () => mwInstall(h, kind) });
      return el('div', { className: 'item' },
        icon(h.icon_url),
        el('div', { className: 'grow' },
          el('div', { className: 't', textContent: h.title }),
          el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) }),
          el('div', { className: 'd', textContent: h.description })),
        btn);
    }),
    ...(hits.length ? [el('button', { className: 'm-btn', textContent: 'More results…', onclick: () => { openAdd(); $('#addSearch').value = MW.q; setBKind(kind); } })] : []))));
}

async function mOpenVersions(m) {
  const info = M.updates[mKey(m)];
  const projectId = m.project_id || (info && info.project_id);
  if (!projectId) return;
  const base = mBase(m.kind);
  $('#versionTitle').textContent = t('{0} – versions', [mName(m)]);
  const box = $('#versionList');
  box.replaceChildren(el('p', { className: 'note', textContent: 'Loading…' }));
  $('#versionDialog').showModal();
  let versions = [];
  try {
    versions = await invoke('list_versions', { id: base.id, kind: base.kind, projectId });
  } catch (e) {
    box.replaceChildren(el('p', { className: 'note', textContent: String(e) }));
    return;
  }
  if (!versions.length) { box.replaceChildren(el('p', { className: 'note', textContent: 'No compatible versions.' })); return; }
  const currentId = m.version_id || (info && info.up_to_date ? info.version_id : null);
  box.replaceChildren(...versions.map((v) => {
    const isCurrent = v.id === currentId;
    return el('div', { className: 'item' },
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: v.version_number }),
        el('div', { className: 'd', textContent: `${v.version_type} · ${v.date_published.slice(0, 10)}` })),
      el('button', {
        className: 'primary small', textContent: isCurrent ? 'Current' : 'Install', disabled: isCurrent,
        onclick: async () => {
          $('#versionDialog').close();
          setStatus(t('Installing {0} {1}…', [mName(m), v.version_number]));
          if (await mSetVersion(m, v.id, base)) setStatus(t('{0} is now {1}', [mName(m), v.version_number]));
          delete M.updates[mKey(m)];
          if (M.inst && M.inst.id === base.id) loadContent({ check: false });
        },
      }));
  }));
}

// --- add content (browse Modrinth for this instance)
const B = { kind: 'mod', world: null, installed: new Set(), timer: null, token: 0 };
const addSize = () => +$('#addLimit').value || PAGE;
let addFilters = null;
let addFilterLabel = () => {};
const addFeed = createFeed({
  fetchPage: (page) => invoke('search_mods_ex', {
    id: M.inst.id,
    kind: B.kind,
    query: $('#addSearch').value.trim(),
    facets: addFilters ? addFilters.facets() : [],
    sort: $('#addSort').value || null,
    offset: (page - 1) * addSize(),
    limit: addSize(),
  }),
  render: (f, from) => renderBResults(from),
  size: addSize,
});
const BQ = { queue: [], keys: new Set(), running: null, busy: false, errors: new Map() };
const bKey = (h) => `${M.inst.id}:${B.kind}:${B.kind === 'datapack' ? B.world : ''}:${h.project_id}`;
const bCtx = () => ({ id: M.inst.id, kind: B.kind, world: B.kind === 'datapack' ? B.world : null });

function openAdd() {
  $('#addTitle').textContent = t('Add content to {0}', [M.inst.name]);
  $('#addSearch').value = '';
  if (!addFilters) {
    addFilters = createFilters({
      box: $('#addFilters'),
      getType: () => B.kind,
      withLoader: false,
      versionSel: null,
      onChange: () => { addFilterLabel(); bSearch(); },
      onCount: () => addFilterLabel(),
    });
    addFilterLabel = bindFilterToggle($('#addFilterBtn'), $('#addFilters'), addFilters);
    $('#addSort').onchange = () => bSearch();
    $('#addLimit').onchange = () => bSearch();
  }
  $('#addDialog').showModal();
  setBKind(M.filter === 'all' ? 'mod' : M.filter);
}
$('#mAdd').onclick = openAdd;
$('#addClose').onclick = () => $('#addDialog').close();

async function setBKind(k) {
  B.kind = k;
  if (addFilters) { addFilters.reset(); addFilterLabel(); }
  document.querySelectorAll('#addChips .m-chip').forEach((c) => c.classList.toggle('active', c.dataset.k === k));
  $('#addWorld').style.display = k === 'datapack' ? 'inline-block' : 'none';
  addFeed.hits = []; addFeed.loaded = false; addFeed.error = null; addFeed.token++;
  B.installed = new Set();
  renderBResults();
  const token = ++B.token;
  const box = $('#addResults');
  if (k === 'mod' && M.inst.loader === 'vanilla') {
    box.replaceChildren(el('p', { className: 'note', textContent: 'Mods need a mod loader. Create a new instance with Fabric, Quilt, Forge or NeoForge.' }));
    return;
  }
  if (k === 'datapack') {
    B.world = await fillWorlds($('#addWorld'), B.world);
    if (token !== B.token) return;
    if (!B.world) {
      box.replaceChildren(el('p', { className: 'note', textContent: 'No worlds yet. Start the game once and create a world, then add datapacks.' }));
      return;
    }
  }
  await loadBInstalled(token);
  bSearch(token);
}
document.querySelectorAll('#addChips .m-chip').forEach((c) => (c.onclick = () => setBKind(c.dataset.k)));
$('#addWorld').onchange = () => { B.world = $('#addWorld').value; setBKind('datapack'); };

async function loadBInstalled(token) {
  let list = [];
  try { list = await invoke('list_mods', bCtx()); } catch (e) { /* ignore */ }
  if (token !== B.token) return;
  B.installed = new Set(list.map((m) => m.project_id).filter(Boolean));
}

function bSearch() {
  $('#addResults').replaceChildren(noteEl('Searching…'));
  $('#addResults').scrollTop = 0;
  return addFeed.reset();
}
$('#addSearch').oninput = () => {
  clearTimeout(B.timer);
  B.timer = setTimeout(() => bSearch(), 350);
};

function fmtCount(n) {
  if (n >= 1e6) return (n / 1e6).toFixed(1) + 'M';
  if (n >= 1e3) return (n / 1e3).toFixed(1) + 'k';
  return String(n);
}

// from > 0: only the rows after that index are added; otherwise the list is drawn again (also for button states).
function renderBResults(from = 0) {
  const f = addFeed;
  const box = $('#addResults');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#addPager').replaceChildren(); return; }
  if (!f.hits.length && !f.loaded && box.querySelector('.note')) return; // keep "Searching…" / hints
  f.begin(box, from);
  if (f.loaded && !f.hits.length) box.append(noteEl('Nothing found.'));
  for (const h of f.hits.slice(from)) {
    const st = bButtonState(h);
    const btn = el('button', { className: 'primary small', textContent: st.label, disabled: st.disabled });
    btn.onclick = () => bInstall(h);
    const row = el('div', { className: 'item' },
      icon(h.icon_url),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: h.title }),
        el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) }),
        el('div', { className: 'd', textContent: h.description })),
      ...(favKindOk(B.kind) ? [favStar(h, B.kind)] : []),
      btn);
    row._hit = h;
    box.append(row);
  }
  f.finish(box, $('#addPager'));
}

function bInstall(h) {
  const key = bKey(h);
  if (BQ.keys.has(key)) return;
  BQ.errors.delete(key);
  BQ.keys.add(key);
  BQ.queue.push({ key, ...bCtx(), hit: h });
  paintBButtons();
  bProcess();
}

// Label and enabled state of one result's button.
function bButtonState(h) {
  const key = bKey(h);
  if (B.installed.has(h.project_id)) return { label: 'Installed', disabled: true };
  if (key === BQ.running) return { label: 'Installing…', disabled: true };
  if (BQ.keys.has(key)) return { label: 'Queued', disabled: true };
  if (BQ.errors.has(key)) return { label: 'Retry', disabled: false };
  return { label: 'Install', disabled: false };
}

// Only buttons and the error line change. The rows stay in place, so the list keeps its scroll position.
function paintBButtons() {
  for (const row of $('#addResults').querySelectorAll('.item')) {
    const h = row._hit;
    if (!h) continue;
    const btn = row.querySelector('button.primary');
    if (!btn) continue;
    const st = bButtonState(h);
    btn.textContent = st.label;
    btn.disabled = st.disabled;
    const msg = BQ.errors.get(bKey(h));
    let err = row.querySelector('.err');
    if (msg && !err) {
      err = el('div', { className: 'd err' });
      row.querySelector('.grow').append(err);
    }
    if (msg) err.textContent = msg;
    else if (err) err.remove();
  }
}

async function bProcess() {
  if (BQ.busy) return;
  BQ.busy = true;
  while (BQ.queue.length) {
    const item = BQ.queue.shift();
    BQ.running = item.key;
    const waiting = BQ.queue.length ? t(' ({0} more queued)', [BQ.queue.length]) : '';
    setStatus(t('Installing {0}…{1}', [item.hit.title, waiting]));
    paintBButtons();
    try {
      const added = await invoke('install_mod', { id: item.id, kind: item.kind, world: item.world, projectId: item.hit.project_id });
      setStatus(added.length ? 'Installed ' + added.map((m) => m.title).join(', ') : 'Already installed');
    } catch (e) {
      BQ.errors.set(item.key, String(e));
      setStatus(t('{0}: {1}', [item.hit.title, e]), true);
    }
    BQ.running = null;
    BQ.keys.delete(item.key);
    if (M.inst && M.inst.id === item.id) {
      if (B.kind === item.kind) await loadBInstalled(B.token);
      loadContent({ check: false });
    }
    paintBButtons();
  }
  BQ.busy = false;
}

// --- worlds
async function loadWorldsTab() {
  if (!M.inst) return;
  const id = M.inst.id;
  const box = $('#wRows');
  box.replaceChildren(el('div', { className: 'm-empty', textContent: 'Loading…' }));
  let worlds = [];
  try { worlds = await invoke('list_world_infos', { id }); } catch (e) { setStatus(String(e), true); }
  if (!M.inst || M.inst.id !== id || activeMTab !== 'worlds') return;
  box.replaceChildren();
  if (!worlds.length) {
    box.append(el('div', { className: 'm-empty', textContent: 'No worlds yet. Start the game and create one.' }));
    return;
  }
  const running = !!games[id];
  for (const w of worlds) {
    box.append(el('div', { className: 'w-row' },
      w.icon ? el('img', { className: 'w-icon', src: w.icon }) : el('div', { className: 'w-icon' }),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: w.folder }),
        el('div', { className: 'd', textContent: w.last_modified ? tr('Last played') + ' ' + new Date(w.last_modified * 1000).toLocaleString(locale()) : '' })),
      el('div', { className: 'm-actions' },
        el('button', {
          className: 'primary small', textContent: 'Play', disabled: running,
          title: running ? 'The instance is already running' : 'Start Minecraft and join this world',
          onclick: () => play(id, w.folder),
        }),
        el('button', { className: 'm-btn', textContent: 'Open folder', onclick: () => invoke('open_world_folder', { id, folder: w.folder }).catch((e) => setStatus(String(e), true)) }))));
  }
}
$('#wOpen').onclick = () => invoke('open_path', { id: M.inst.id, rel: 'saves' }).catch((e) => setStatus(String(e), true));

// --- files
const F = { rel: '' };
const ICON_FOLDER = 'M3 7h6l2 2h10v10H3z';
const ICON_FILE = 'M6 3h8l4 4v14H6zM14 3v4h4';
const ICON_OPEN = 'M14 4h6v6M20 4l-9 9M10 6H5v13h13v-5';
const joinRel = (a, b) => (a ? `${a}/${b}` : b);

function fmtSize(n) {
  if (n >= 1048576) return (n / 1048576).toFixed(1) + ' MB';
  if (n >= 1024) return Math.round(n / 1024) + ' KB';
  return n + ' B';
}

function renderCrumbs() {
  const parts = F.rel ? F.rel.split('/') : [];
  const nodes = [el('button', { className: 'link', textContent: 'game', onclick: () => loadFilesTab('') })];
  parts.forEach((p, i) => {
    nodes.push(el('span', { textContent: '/' }));
    nodes.push(el('button', { className: 'link', textContent: p, onclick: () => loadFilesTab(parts.slice(0, i + 1).join('/')) }));
  });
  $('#fCrumbs').replaceChildren(...nodes);
}

async function loadFilesTab(rel = F.rel) {
  if (!M.inst) return;
  const id = M.inst.id;
  F.rel = rel;
  renderCrumbs();
  let list = [];
  try { list = await invoke('list_files', { id, rel }); } catch (e) { setStatus(String(e), true); }
  if (!M.inst || M.inst.id !== id || F.rel !== rel) return;
  const box = $('#fRows');
  box.replaceChildren();
  if (!list.length) box.append(el('div', { className: 'm-empty', textContent: 'This folder is empty.' }));
  for (const f of list) {
    const path = joinRel(rel, f.name);
    box.append(el('div', { className: 'f-row' + (f.is_dir ? ' dir' : ''), onclick: f.is_dir ? () => loadFilesTab(path) : null },
      svg(f.is_dir ? ICON_FOLDER : ICON_FILE),
      el('div', { className: 'grow' }, el('div', { className: 't', textContent: f.name, title: f.name })),
      el('div', { className: 'd f-size', textContent: f.is_dir ? '' : fmtSize(f.size) }),
      el('div', { className: 'd f-date', textContent: f.modified ? new Date(f.modified * 1000).toLocaleDateString(locale()) : '' }),
      el('div', { className: 'm-actions' },
        el('button', { className: 'm-icon-btn', title: 'Show in Explorer', onclick: (e) => { e.stopPropagation(); invoke('open_path', { id, rel: path }).catch((err) => setStatus(String(err), true)); } }, svg(ICON_OPEN)),
        el('button', { className: 'm-icon-btn del', title: 'Delete', onclick: (e) => { e.stopPropagation(); deleteFile(rel, f); } }, svg(ICON_TRASH)))));
  }
}

async function deleteFile(rel, f) {
  const text = f.is_dir ? 'The folder and everything in it will be deleted.' : 'The file will be deleted.';
  if (!(await confirmDialog(t('Delete "{0}"?', [f.name]), text, 'Delete', 'delete'))) return;
  try { await invoke('delete_file', { id: M.inst.id, rel: joinRel(rel, f.name) }); } catch (e) { setStatus(String(e), true); }
  loadFilesTab(rel);
}

$('#fAdd').onclick = async () => {
  let paths = null;
  try { paths = await window.__TAURI__.dialog.open({ multiple: true }); } catch (e) { setStatus(String(e), true); return; }
  if (!paths || !paths.length) return;
  try {
    const n = await invoke('add_files', { id: M.inst.id, rel: F.rel, paths });
    setStatus(t('Added {0} file(s)', [n]));
  } catch (e) { setStatus(String(e), true); }
  loadFilesTab(F.rel);
};
$('#fOpen').onclick = () => invoke('open_path', { id: M.inst.id, rel: F.rel }).catch((e) => setStatus(String(e), true));

// --- options
let installToken = 0;

function setIconPreview() {
  const i = M.inst;
  $('#oIcon').style.cssText = coverCss(i.id);
  $('#oIcon').textContent = icons[i.id] ? '' : (i.name[0] || '?').toUpperCase();
}

// Which Java a Minecraft version needs (Mojang raises it with some releases). null = unknown, e.g. snapshots.
function javaForMinecraft(v) {
  const m = /^(\d+)\.(\d+)(?:\.(\d+))?/.exec(v || '');
  if (!m) return null;
  const [a, b, c] = [+m[1], +m[2], +(m[3] || 0)];
  if (a >= 26) return 25;
  if (a !== 1) return null;
  if (b <= 16) return 8;
  if (b === 17) return 16;
  if (b <= 19 || (b === 20 && c <= 4)) return 17;
  return 21;
}

async function updateJavaInfo(version) {
  const box = $('#oJavaInfo');
  if (!box) return;
  const need = javaForMinecraft(version);
  let custom = '';
  try { custom = (await invoke('get_settings')).java_path || ''; } catch (e) { /* the hint still works */ }
  const parts = [];
  if (need) parts.push(t('Minecraft {0} needs Java {1} or newer.', [version, need]));
  parts.push(custom
    ? t('You chose your own Java in Settings > General ({0}). Nyx uses it for every instance, so it must be Java {1} or newer for this one.', [custom, need || '?'])
    : t('Nyx picks or downloads the right Java for this version automatically. You do not have to install anything.'));
  box.textContent = parts.join(' ');
}

function fillOptions() {
  const i = M.inst;
  if (!i) return;
  updateJavaInfo(i.mc_version);
  updateSyncOptions();
  $('#oName').value = i.name;
  $('#oMin').value = i.min_mem_mb;
  $('#oMax').value = i.max_mem_mb;
  $('#oJvm').value = i.extra_jvm_args.join(' ');
  setIconPreview();
  $('#oLoader').value = i.loader;
  fillOVersions(i.mc_version, ++installToken);
  fillExtraOptions();
}

async function fillOVersions(selected, token) {
  const loader = $('#oLoader').value;
  let versions = [];
  try { versions = await invoke('release_versions', { loader }); } catch (e) { versions = []; }
  if (token !== installToken) return;
  // keep the current version selectable even if the list does not contain it (e.g. offline)
  if (selected === M.inst.mc_version && loader === M.inst.loader && !versions.includes(selected)) versions = [selected, ...versions];
  $('#oVersion').replaceChildren(...versions.map((v) => el('option', { value: v, textContent: v })));
  if (versions.includes(selected)) $('#oVersion').value = selected;
  await fillOLoaderVersions(token);
}

async function fillOLoaderVersions(token) {
  const loader = $('#oLoader').value;
  const modded = loader !== 'vanilla';
  $('#oLoaderVerWrap').style.display = modded ? 'flex' : 'none';
  if (!modded) return;
  let list = [];
  try { list = await invoke('loader_versions', { loader, mcVersion: $('#oVersion').value }); } catch (e) { list = []; }
  if (token !== installToken) return;
  const i = M.inst;
  const pinned = i.loader === loader && $('#oVersion').value === i.mc_version ? i.loader_version : null;
  $('#oLoaderVer').replaceChildren(
    el('option', { value: '', textContent: 'Newest (chosen at launch)' }),
    ...list.map((v) => el('option', { value: v, textContent: v })));
  $('#oLoaderVer').value = pinned && list.includes(pinned) ? pinned : '';
}
$('#oLoader').onchange = () => fillOVersions($('#oVersion').value, ++installToken);
$('#oVersion').onchange = () => { updateJavaInfo($('#oVersion').value); fillOLoaderVersions(++installToken); };

$('#oApplyInstall').onclick = async () => {
  const i = M.inst;
  const loader = $('#oLoader').value;
  const mcVersion = $('#oVersion').value;
  const loaderVersion = loader !== 'vanilla' ? ($('#oLoaderVer').value || null) : null;
  if (!(await confirmDialog('Change installation?', 'Mods stay as they are and may not work with the new version. Check the Content tab for updates afterwards.', 'Change', 'update'))) return;
  try {
    M.inst = await invoke('change_installation', { id: i.id, mcVersion, loader, loaderVersion });
    current = M.inst;
    M.updates = {};
    renderMHeader();
    fillOptions();
    setStatus(t('Now {0} {1}. Check the Content tab for updates.', [LOADER_NAMES[loader], mcVersion]));
  } catch (e) { setStatus(String(e), true); }
};

$('#oIconPick').onclick = async () => {
  let path = null;
  try {
    path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Image', extensions: ['png', 'jpg', 'jpeg', 'webp', 'gif'] }] });
  } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try {
    icons[M.inst.id] = await invoke('set_icon', { id: M.inst.id, path });
    setIconPreview();
    renderMHeader();
  } catch (e) { setStatus(String(e), true); }
};

$('#oIconClear').onclick = async () => {
  try { await invoke('clear_icon', { id: M.inst.id }); } catch (e) { setStatus(String(e), true); return; }
  delete icons[M.inst.id];
  setIconPreview();
  renderMHeader();
};

$('#oSaveName').onclick = async () => {
  try {
    M.inst = await invoke('rename_instance', { id: M.inst.id, name: $('#oName').value });
    current = M.inst;
    names[M.inst.id] = M.inst.name;
    renderMHeader();
    setIconPreview();
    setStatus('Name saved');
  } catch (e) { setStatus(String(e), true); }
};

$('#oSaveMem').onclick = async () => {
  try {
    M.inst = await invoke('update_instance_settings', {
      id: M.inst.id,
      minMemMb: Number($('#oMin').value),
      maxMemMb: Number($('#oMax').value),
      jvmArgs: $('#oJvm').value,
    });
    current = M.inst;
    setStatus('Settings saved');
    syncRam();
  } catch (e) { setStatus(String(e), true); }
};

$('#oFolder').onclick = () => invoke('open_folder', { id: M.inst.id }).catch((e) => setStatus(String(e), true));
$('#oDuplicate').onclick = () => duplicateInstance(M.inst.id);

$('#oExport').onclick = async () => {
  let path = null;
  try {
    path = await window.__TAURI__.dialog.save({ defaultPath: `${M.inst.name}.mrpack`, filters: [{ name: 'Modrinth modpack', extensions: ['mrpack'] }] });
  } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  setStatus('Exporting…');
  try {
    const r = await invoke('export_mrpack', { id: M.inst.id, path });
    setStatus(t('Exported: {0} files linked from Modrinth, {1} files included in the pack', [r.linked, r.included]));
  } catch (e) { setStatus(String(e), true); }
};

$('#oDelete').onclick = async () => {
  const i = M.inst;
  if (games[i.id]) { setStatus('Stop the instance before deleting it', true); return; }
  if (!(await confirmDialog(t('Delete "{0}"?', [i.name]), 'Worlds, mods and settings of this instance will be lost.', 'Delete', 'delete'))) return;
  try {
    await invoke('delete_instance', { id: i.id });
    M.inst = null;
    current = null;
    showTab('instances');
    refresh();
  } catch (e) { setStatus(String(e), true); }
};

// ---------- modpack updates ----------
async function checkPackUpdate() {
  const banner = $('#mPackBanner');
  banner.style.display = 'none';
  if (!M.inst || !M.inst.modpack) return;
  const id = M.inst.id;
  let info = null;
  try { info = await invoke('check_modpack_update', { id }); } catch (e) { return; }
  if (!info || !M.inst || M.inst.id !== id) return;
  banner.replaceChildren(
    el('div', { className: 'grow' },
      el('strong', { textContent: t('{0}: update available', [info.title]) }),
      el('div', { className: 'd', textContent: t('{0} → {1}. Your worlds and the mods you added yourself stay.', [info.current, info.latest]) })),
    el('button', { className: 'primary small', textContent: 'Update modpack', onclick: () => runModpackUpdate(M.inst) }));
  banner.style.display = 'flex';
}

async function runModpackUpdate(inst, { confirmed = false } = {}) {
  if (games[inst.id]) { setStatus('Stop the instance before updating it', true); return; }
  if (importing) return;
  if (!confirmed && S.data.behavior.confirmDialogs.update !== false) {
    // the list of changes first; without it (offline, unknown pack data) the plain question
    const answer = await showPackChanges(inst);
    if (answer === 'cancel') return;
    if (answer === 'unavailable'
      && !(await confirmDialog(t('Update "{0}"?', [inst.name]), 'Files of the old pack version are replaced or removed. Worlds and mods you added yourself stay.', 'Update', 'update'))) return;
  }
  setImporting(true);
  setStatus('Updating the modpack…');
  try {
    const updated = await invoke('update_modpack', { id: inst.id });
    setStatus(t('Updated "{0}" to {1}', [updated.name, updated.modpack ? updated.modpack.version_number : tr('the newest version')]));
    if (M.inst && M.inst.id === updated.id) {
      M.inst = updated;
      current = updated;
      $('#mPackBanner').style.display = 'none';
      renderMHeader();
      fillOptions();
      loadContent({ check: true });
    }
  } catch (e) { setStatus(String(e), true); }
  if (!anyStarting()) $('#bar').style.display = 'none';
  setImporting(false);
  refresh();
}

// What an update would change: added, changed and removed mods, other files, game and loader versions.
// Resolves to 'update', 'cancel' or 'unavailable' (no list could be made: offline, unknown pack data).
async function showPackChanges(inst) {
  const d = $('#pcDialog');
  $('#pcTitle').textContent = t('Update "{0}"?', [inst.name]);
  $('#pcSub').textContent = tr('Looking at what changes…');
  $('#pcWarn').textContent = '';
  $('#pcList').replaceChildren();
  $('#pcGo').disabled = true;
  return new Promise((resolve) => {
    let answer = 'cancel';
    d.onclose = () => resolve(answer);
    $('#pcCancel').onclick = () => d.close();
    $('#pcGo').onclick = () => { answer = 'update'; d.close(); };
    d.showModal();
    invoke('modpack_changes', { id: inst.id }).then((c) => {
      if (!d.open) return;
      renderPackChanges(c);
      $('#pcGo').disabled = false;
    }).catch(() => {
      if (!d.open) return;
      answer = 'unavailable';
      d.close();
    });
  });
}

function renderPackChanges(c) {
  const list = $('#pcList');
  const m = c.mods;
  const f = c.files;
  const files = f.added.items.length + f.changed.items.length + f.removed.items.length + f.added.more + f.changed.more + f.removed.more;
  $('#pcTitle').textContent = t('{0}: {1} → {2}', [c.title || '', c.from, c.to]);
  $('#pcSub').textContent = t('{0} mods added, {1} changed, {2} removed. {3} other files change.', [m.added.length, m.changed.length, m.removed.length, files]);
  $('#pcWarn').textContent = c.game.some((g) => g.name === 'Minecraft')
    ? tr('The Minecraft version changes. Mods you added yourself may not work with the new version.')
    : (c.game.length ? tr('The mod loader changes. Mods you added yourself may need a new version.') : '');
  const section = (title, rows, open = false) => (rows.length
    ? el('details', { open }, el('summary', { textContent: `${tr(title)} (${rows.length})` }), ...rows)
    : null);
  const row = (name, detail) => el('div', { className: 'sync-row' }, el('strong', { textContent: name }), ' ', el('span', { className: 'note', textContent: detail || '' }));
  const fileRows = (x) => [
    ...x.items.map((p) => row(p.replace(/^(client-|server-)?overrides\//, ''))),
    ...(x.more ? [el('div', { className: 'note', textContent: t('… and {0} more', [x.more]) })] : []),
  ];
  list.replaceChildren(...[
    section('Game and loader', c.game.map((g) => row(g.name, `${g.from} → ${g.to}`)), true),
    section('Added mods', m.added.map((x) => row(x.name, x.version)), m.added.length <= 30),
    section('Changed mods', m.changed.map((x) => row(x.name, `${x.from} → ${x.to}`)), m.changed.length <= 30),
    section('Removed mods', m.removed.map((x) => row(x.name, x.version)), m.removed.length <= 30),
    section('New files of the pack', fileRows(f.added)),
    section('Changed files of the pack', fileRows(f.changed)),
    section('Removed files of the pack', fileRows(f.removed)),
  ].filter(Boolean));
  if (!list.children.length) list.append(el('p', { className: 'note', textContent: 'The files of the pack are the same. Only the version number changes.' }));
}

// At the start of a modpack instance: a hint when the pack has an update. The check never waits long, and
// offline the game just starts. Resolves to true if the game should start now.
const packChecking = new Set();

async function packHintBeforePlay(id) {
  const inst = (LIB.list || []).find((i) => i.id === id) || (M.inst && M.inst.id === id ? M.inst : null);
  if (!inst || !inst.modpack || S.data.behavior.updates.packHint === false) return true;
  if (packChecking.has(id)) return false;
  packChecking.add(id);
  let info = null;
  try {
    setStatus(t('{0}: Checking the modpack…', [inst.name]));
    info = await Promise.race([invoke('check_modpack_update', { id }), new Promise((r) => setTimeout(() => r(null), 3500))]);
  } catch (e) { info = null; }
  packChecking.delete(id);
  if (!info || (S.data.behavior.updates.packSkip || {})[id] === info.latest) return true;
  let choice;
  for (;;) {
    choice = await packHintDialog(inst, info);
    if (choice !== 'changes') break;
    if ((await showPackChanges(inst)) === 'update') { choice = 'confirmed'; break; }
  }
  if (choice === 'update' || choice === 'confirmed') { runModpackUpdate(inst, { confirmed: choice === 'confirmed' }); return false; }
  if (choice === 'skip') setCfg('behavior.updates.packSkip', { ...(S.data.behavior.updates.packSkip || {}), [id]: info.latest });
  if (choice === 'play' || choice === 'skip') return true;
  setStatus('');
  return false;
}

function packHintDialog(inst, info) {
  const d = $('#phDialog');
  $('#phTitle').textContent = t('{0}: update available', [info.title || inst.name]);
  $('#phText').textContent = t('{0} → {1}. Your worlds and the mods you added yourself stay.', [info.current, info.latest]);
  for (const [btn, value] of [['#phChanges', 'changes'], ['#phSkip', 'skip'], ['#phPlay', 'play'], ['#phUpdate', 'update']]) {
    $(btn).onclick = () => d.close(value);
  }
  return new Promise((resolve) => {
    d.returnValue = '';
    d.onclose = () => resolve(d.returnValue || 'cancel');
    d.showModal();
  });
}

// ---------- Modrinth search rows (Home and Discover) ----------
function hitRow(h, type, onInstall) {
  return el('div', { className: 'item' },
    icon(h.icon_url),
    el('div', { className: 'grow' },
      el('div', { className: 't', textContent: h.title }),
      el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) }),
      el('div', { className: 'd', textContent: h.description })),
    ...(favKindOk(type) ? [favStar(h, type)] : []),
    el('button', { className: 'm-btn', textContent: 'View', onclick: () => invoke('open_url', { url: `https://modrinth.com/${type}/${h.slug}` }).catch((e) => setStatus(String(e), true)) }),
    el('button', { className: 'primary small', textContent: 'Install', onclick: () => onInstall(h) }));
}

const installModpackFrom = (h) => runImport(t('Downloading {0}…', [h.title]), () => invoke('install_modpack', { projectId: h.project_id }));

// ---------- Home ----------
let homePacksLoaded = false;

const homeVisible = (id) => (S.data.home.sections.find((s) => s.id === id) || { visible: !HOME_OFF.includes(id) }).visible;

// ---------- home: hero with the skin, instance cards ----------
let heroList = [];      // all instances, last played first
let heroPickId = null;  // instance picked in the play dropdown; null = last played
let heroSkinSeq = 0;

// The instance the hero plays: the picked one, otherwise the last played.
function heroInstance() {
  return heroList.find((i) => i.id === heroPickId) || heroList[0] || null;
}

let heroViewer = null;
let heroCapeAsked = false;

// The home screen's 3D player: the account's skin and the cape it wears (Microsoft accounts only).
async function renderHeroSkin() {
  const canvas = $('#heroSkin');
  if (!canvas) return;
  if (!heroViewer) heroViewer = new HeroViewer(canvas);
  const seq = ++heroSkinSeq;
  const acc = accountList.find((a) => a.active) || null;
  const microsoft = !!acc && acc.kind === 'microsoft';
  $('#heroName').textContent = acc ? acc.name : tr('Sign in');
  $('#avatar').dataset.name = acc ? acc.name : tr('Sign in');
  let src = microsoft ? await skinPreviewFetch(acc) : null;
  const img = await loadSkinImage(src || 'skins/default/steve.png');
  if (seq !== heroSkinSeq || !img) return;
  heroViewer.setSkin(img, isSlimSkin(img));
  if (microsoft && !CP.ownedLoaded && !heroCapeAsked) {
    heroCapeAsked = true;
    loadCapes().then(() => renderHeroSkin());
  }
  const cape = microsoft && CP.ownedLoaded ? activeOwnedCape() : null;
  const capeImg = cape && cape.image ? await loadImage(cape.image) : null;
  if (seq !== heroSkinSeq) return;
  heroViewer.setCape(capeImg);
}

function renderHeroText() {
  const sub = $('#heroSub');
  const bar = $('#heroPlaybar');
  if (!sub || !bar) return;
  const i = heroInstance();
  bar.replaceChildren();
  renderHeroState();
  if (!i) {
    sub.textContent = tr('No instance yet');
    bar.append(el('button', { className: 'primary hero-create', textContent: 'Create instance', onclick: () => showTab('instances') }));
    return;
  }
  if (heroPickId) sub.textContent = `${i.name} · ${i.mc_version} · ${loaderLabel(i)}`;
  else if (i.last_played) sub.textContent = t('Last played: {0}', [i.name]);
  else sub.textContent = tr('Not played yet');
  const menu = el('div', { className: 'split-menu', hidden: true },
    ...heroList.map((x) => el('button', { className: 'split-item' + (x.id === i.id ? ' on' : ''), onclick: () => heroPick(x.id) },
      el('span', { className: 'si-name', textContent: x.name }),
      el('span', { className: 'si-d', textContent: `${x.mc_version} · ${loaderLabel(x)}` }))));
  const arrow = el('button', { className: 'split-arrow', title: 'Choose instance', textContent: '▲' });
  arrow.setAttribute('aria-haspopup', 'listbox');
  arrow.setAttribute('aria-expanded', 'false');
  arrow.onclick = (e) => {
    e.stopPropagation();
    menu.hidden = !menu.hidden;
    arrow.setAttribute('aria-expanded', String(!menu.hidden));
  };
  const play = playButton(i.id);
  bar.append(el('div', { className: 'split' }, play, arrow, menu));
  updateButtons();
}

// Version line, "ready" state and the status bar of the home screen.
function renderHeroState() {
  const i = heroInstance();
  const state = i ? playState(i.id) : null;
  $('#heroVersion').textContent = i ? `Version ${i.mc_version} · ${loaderLabel(i)}` : '';
  $('#heroState').textContent = !state ? '' : state.danger ? tr('Running') : state.disabled ? tr('Starting…') : tr('Ready to play');
  const gb = (mb) => +(mb / 1024).toFixed(1);
  $('#hsRam').textContent = i && SYS_MB ? t('RAM: {0} of {1} GB', [gb(i.max_mem_mb), Math.round(SYS_MB / 1024)]) : '';
  $('#hsNet').textContent = tr(navigator.onLine ? 'Online' : 'Offline');
  $('#hsNet').classList.toggle('on', navigator.onLine);
  $('#hsProfile').textContent = i ? t('Instance: {0}', [i.name]) : '';
}
window.addEventListener('online', renderHeroState);
window.addEventListener('offline', renderHeroState);
{
  const original = updateButtons;
  updateButtons = function () { original(); renderHeroState(); };
}

async function loadHeroWeek() {
  let sessions = [];
  try { sessions = await invoke('get_sessions'); } catch (e) { /* ignore */ }
  const since = Date.now() / 1000 - 7 * 86400;
  $('#heroWeek').textContent = fmtDur(sessions.filter((x) => x.start >= since).reduce((a, x) => a + x.secs, 0));
}

function heroPick(id) {
  heroPickId = id;
  renderHeroText();
}

// One instance as a card: cover, name, version and loader, and a Play button.
function homeCard(i) {
  names[i.id] = i.name;
  return el('div', { className: 'home-card', onclick: () => openDetail(i.id) },
    el('div', { className: 'hc-cover', style: coverCss(i.id), textContent: icons[i.id] ? '' : (i.name[0] || '?').toUpperCase() }),
    el('div', { className: 'hc-body' },
      el('div', { className: 't', textContent: i.name }),
      el('div', { className: 'd', textContent: `${i.mc_version} · ${loaderLabel(i)}` })),
    playButton(i.id));
}

async function loadHome() {
  applyHomeLayout();
  let list = [];
  try { list = await invoke('list_instances'); } catch (e) { /* ignore */ }
  await loadIcons();
  for (const i of list) names[i.id] = i.name;
  const sorted = [...list].sort((a, b) => (b.last_played || 0) - (a.last_played || 0));
  heroList = sorted;
  renderHeroText();
  renderHeroSkin();
  loadHeroWeek();
  $('#homeDock').replaceChildren(...(sorted.length ? sorted.slice(0, 3).map(homeCard)
    : [el('p', { className: 'note', textContent: 'No instance yet' })]));
  updateButtons();
  if (homeVisible('recent')) {
    const count = Math.min(20, Math.max(1, +S.data.home.recentCount || 5));
    const box = $('#homeRecent');
    box.replaceChildren();
    if (!sorted.length) box.append(el('p', { className: 'note', textContent: 'No instances yet. Create one in the Library or install a modpack below.' }));
    for (const i of sorted.slice(0, count)) box.append(homeCard(i));
    updateButtons();
  }
  if (homeVisible('favinst')) renderHomeFavs(list);
  if (homeVisible('stats')) loadHomeStats(list);
  if (homeVisible('packs')) loadHomePacks();
}

function renderHomeFavs(list) {
  const box = $('#homeFavs');
  const favs = list.filter((i) => peekMeta(i.id).favorite);
  box.replaceChildren();
  if (!favs.length) box.append(el('p', { className: 'note', textContent: 'Mark an instance as favorite in the library to see it here.' }));
  for (const i of favs) box.append(homeCard(i));
  updateButtons();
}

// Buttons of the home screen: data-go opens a tab, data-action runs the update check.
const heroRoot = $('#hero');
if (heroRoot) heroRoot.addEventListener('click', (e) => {
  const go = e.target.closest('[data-go]');
  if (go) { showTab(go.dataset.go); return; }
  const link = e.target.closest('[data-link]');
  if (link) { invoke('open_url', { url: link.dataset.link }).catch((err) => setStatus(String(err), true)); return; }
  if (e.target.closest('[data-cape]')) { showTab('skins'); openCapeEditor({}); return; }
  if (e.target.closest('[data-action="updates"]')) {
    if ($('#homeWin').hidden) $('#homeCheck').click(); else $('#homeWin').hidden = true;
  }
});
// A started update check (here or from quick search) shows its results.
$('#homeCheck').addEventListener('click', () => { $('#homeWin').hidden = false; });

// The update window: close (button or Esc), enlarge/shrink, or drag its left and bottom edge.
{
  const win = $('#homeWin');
  const KEY = 'homeWinSize';
  const resize = (w, h) => {
    win.style.width = w ? `${Math.max(280, w)}px` : '';
    win.style.height = h ? `${Math.max(220, h)}px` : '';
  };
  const remember = () => { try { localStorage.setItem(KEY, JSON.stringify([parseInt(win.style.width, 10) || 0, parseInt(win.style.height, 10) || 0])); } catch (e) { /* not stored */ } };
  try { resize(...JSON.parse(localStorage.getItem(KEY) || '[0,0]')); } catch (e) { /* default size */ }
  $('#hwClose').onclick = () => { win.hidden = true; };
  $('#hwSize').onclick = () => {
    const max = win.parentElement.getBoundingClientRect();
    const big = win.offsetWidth >= max.width - 40;
    if (big) resize(0, 0); else resize(max.width, max.height);
    remember();
  };
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && !win.hidden && currentTab === 'home' && !document.querySelector('dialog[open]')) win.hidden = true;
  });
  win.querySelectorAll('[data-grip]').forEach((grip) => {
    grip.onpointerdown = (e) => {
      e.preventDefault();
      const start = win.getBoundingClientRect();
      const max = win.parentElement.getBoundingClientRect();
      const { clientX: x, clientY: y } = e;
      grip.setPointerCapture(e.pointerId);
      grip.onpointermove = (m) => {
        const w = grip.dataset.grip.includes('w') ? Math.min(max.width - 24, start.width + x - m.clientX) : parseInt(win.style.width, 10);
        const h = grip.dataset.grip.includes('h') ? Math.min(max.height - 24, start.height + m.clientY - y) : parseInt(win.style.height, 10);
        resize(w, h);
      };
      grip.onlostpointercapture = () => { grip.onpointermove = null; remember(); };
    };
  });
}
// Close the instance dropdown when clicking anywhere else.
document.addEventListener('click', (e) => {
  const menu = document.querySelector('#heroPlaybar .split-menu');
  if (menu && !menu.hidden && !e.target.closest('.split')) menu.hidden = true;
});

async function loadHomeStats(list) {
  let sessions = [];
  try { sessions = await invoke('get_sessions'); } catch (e) { /* ignore */ }
  const week = sessions.filter((s) => s.start >= Date.now() / 1000 - 7 * 86400);
  const card = (v, k) => el('div', { className: 'stat-card' }, el('div', { className: 'v', textContent: v }), el('div', { className: 'k', textContent: k }));
  $('#homeStats').replaceChildren(
    card(fmtDur(week.reduce((a, s) => a + s.secs, 0)), 'Last 7 days'),
    card(String(week.length), 'Sessions'),
    card(fmtDur(list.reduce((a, i) => a + (i.played_secs || 0), 0)), 'Total playtime'));
}
$('#homeStatsMore').onclick = () => showTab('stats');

async function loadHomePacks() {
  if (homePacksLoaded) return;
  const box = $('#homePacks');
  let hits = [];
  try {
    hits = (await invoke('discover_search', { projectType: 'modpack', query: '', mcVersion: null, loader: null, sort: null, offset: 0 })).hits;
  } catch (e) {
    box.replaceChildren(el('p', { className: 'note', textContent: 'Could not load modpacks. Are you offline?' }));
    return;
  }
  homePacksLoaded = true;
  box.replaceChildren(...hits.slice(0, 6).map((h) => hitRow(h, 'modpack', installModpackFrom)));
}
$('#homeMore').onclick = () => { showTab('discover'); setDiscoverType('modpack'); };

// Looks at every instance, one after the other, so it can take a while with many instances.
// With `apply` it also installs updates for mods, resource packs and shaders (never modpacks: those ask first).
let updateCheckRunning = false;

async function checkAllUpdates({ apply = false, quiet = false } = {}) {
  if (updateCheckRunning) return null;
  updateCheckRunning = true;
  let list = [];
  try { list = await invoke('list_instances'); } catch (e) { if (!quiet) setStatus(String(e), true); }
  const rows = [];
  let applied = 0;
  let n = 0;
  for (const i of list) {
    if (!quiet) setStatus(t('Checking for updates {0}/{1}: {2}', [++n, list.length, i.name]));
    let pack = null;
    if (i.modpack) { try { pack = await invoke('check_modpack_update', { id: i.id }); } catch (e) { /* offline */ } }
    let count = 0;
    for (const kind of ['mod', 'resourcepack', 'shader']) {
      let found = [];
      try { found = (await invoke('check_updates', { id: i.id, kind, world: null })).filter((u) => !u.up_to_date); } catch (e) { continue; }
      if (apply && !games[i.id]) {
        for (const u of found) {
          try { await invoke('set_version', { id: i.id, kind, world: null, filename: u.filename, versionId: u.version_id }); applied++; } catch (e) { count++; }
        }
      } else count += found.length;
    }
    if (pack || count) rows.push({ i, pack, count });
  }
  updateCheckRunning = false;
  setCfg('behavior.updates.lastCheck', Math.floor(Date.now() / 1000));
  return { rows, applied };
}

function renderUpdateRows(rows) {
  const box = $('#homeUpdates');
  box.replaceChildren();
  if (!rows.length) box.append(el('p', { className: 'note', textContent: 'Everything is up to date.' }));
  for (const { i, pack, count } of rows) {
    const parts = [];
    if (pack) parts.push(t('Modpack {0} → {1}', [pack.current, pack.latest]));
    if (count) parts.push(count === 1 ? t('{0} content update', [count]) : t('{0} content updates', [count]));
    box.append(el('div', { className: 'item' },
      el('div', { className: 'icon home-icon', style: coverCss(i.id), textContent: icons[i.id] ? '' : (i.name[0] || '?').toUpperCase() }),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: i.name }),
        el('div', { className: 'd', textContent: parts.join(' · ') })),
      ...(pack ? [el('button', { className: 'primary small', textContent: 'Update modpack', onclick: () => runModpackUpdate(i) })] : []),
      el('button', { className: 'm-btn', textContent: 'Open', onclick: () => openDetail(i.id) })));
  }
}

$('#homeCheck').onclick = async () => {
  const btn = $('#homeCheck');
  btn.disabled = true;
  $('#homeUpdates').replaceChildren(el('p', { className: 'note', textContent: 'Checking…' }));
  const res = await checkAllUpdates({ apply: false });
  if (res) {
    setStatus(res.rows.length ? t('{0} instance(s) have updates', [res.rows.length]) : 'Everything is up to date');
    renderUpdateRows(res.rows);
  }
  btn.disabled = false;
};

// ---------- Discover ----------
const PAGE = 20;
const D = { type: 'mod', page: 1, offset: 0, total: 0, token: 0, timer: null, ready: false };
const dSize = () => +$('#dLimit').value || PAGE;
let dFilters = null;
let dFilterLabel = () => {};

async function initDiscover() {
  if (D.ready) return;
  D.ready = true;
  dFilters = createFilters({
    box: $('#dFilters'),
    getType: () => D.type,
    withLoader: true,
    versionSel: $('#dVersion'),
    onChange: () => { dFilterLabel(); D.page = 1; discoverSearch(false); },
    onCount: () => dFilterLabel(),
  });
  dFilterLabel = bindFilterToggle($('#dFilterBtn'), $('#dFilters'), dFilters);
  await mrFillVersions($('#dVersion'), false);
  if ($('#dVersion').options.length < 2) {
    try {
      const versions = await invoke('release_versions', { loader: 'vanilla' });
      $('#dVersion').append(...versions.map((v) => el('option', { value: v, textContent: v })));
    } catch (e) { /* the filter stays on "any version" */ }
  }
  setDiscoverType('mod');
}

function setDiscoverType(type) {
  D.type = type;
  document.querySelectorAll('#dTypes .m-chip').forEach((c) => c.classList.toggle('active', c.dataset.t === type));
  if (dFilters) { dFilters.reset(true); dFilterLabel(); }
  D.page = 1;
  discoverSearch(false);
}
document.querySelectorAll('#dTypes .m-chip').forEach((c) => (c.onclick = () => setDiscoverType(c.dataset.t)));
for (const id of ['#dVersion', '#dSort', '#dLimit']) $(id).onchange = () => { dFilterLabel(); D.page = 1; discoverSearch(false); };
$('#dSearch').oninput = () => {
  clearTimeout(D.timer);
  D.timer = setTimeout(() => { D.page = 1; discoverSearch(false); }, 350);
};

// Numbered pages like on Modrinth, used by every search list: ‹ 1 … 4 5 [6] 7 8 … 99 ›
// Modrinth only serves the first 10,000 results, so the last page is capped.
function renderPagerInto(box, page, total, go, size = PAGE) {
  box.replaceChildren();
  const last = Math.max(1, Math.ceil(Math.min(total, 9900) / size));
  if (last <= 1) return;
  const nav = (n) => () => go(n);
  box.append(
    el('button', { className: 'm-btn', textContent: '«', title: 'First page', disabled: page === 1, onclick: nav(1) }),
    el('button', { className: 'm-btn', textContent: '‹', title: 'Previous page', disabled: page === 1, onclick: nav(page - 1) }));
  const shown = [...new Set([1, last, ...[-2, -1, 0, 1, 2].map((d) => page + d)])].filter((n) => n >= 1 && n <= last).sort((a, b) => a - b);
  let prev = 0;
  for (const n of shown) {
    if (n - prev > 1) box.append(el('span', { textContent: '…' }));
    box.append(el('button', { className: 'm-btn' + (n === page ? ' cur' : ''), textContent: String(n), onclick: nav(n) }));
    prev = n;
  }
  box.append(
    el('button', { className: 'm-btn', textContent: '›', title: 'Next page', disabled: page === last, onclick: nav(page + 1) }),
    el('button', { className: 'm-btn', textContent: '»', title: 'Last page', disabled: page === last, onclick: nav(last) }));
}

const discoverFeed = createFeed({
  fetchPage: (page) => invoke('discover_search_ex', {
    projectType: D.type,
    query: $('#dSearch').value.trim(),
    facets: dFilters ? dFilters.facets() : [],
    sort: $('#dSort').value || null,
    offset: (page - 1) * dSize(),
    limit: dSize(),
  }),
  render: (f, from) => renderDiscover(f, from),
  size: dSize,
});

function discoverSearch() {
  $('#dResults').replaceChildren(noteEl('Searching…'));
  $('#tab-discover').scrollTop = 0;
  return discoverFeed.reset();
}

function renderDiscover(f, from = 0) {
  const box = $('#dResults');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#dPager').replaceChildren(); return; }
  f.begin(box, from);
  if (!f.hits.length) { box.append(noteEl('Nothing found.')); $('#dPager').replaceChildren(); return; }
  const onInstall = D.type === 'modpack' ? installModpackFrom : (h) => openInstallDialog(h, D.type);
  for (const h of f.hits.slice(from)) box.append(hitRow(h, D.type, onInstall));
  f.finish(box, $('#dPager'));
}

// Which instance gets the project?
let installTarget = null;

async function openInstallDialog(hit, type) {
  let list = [];
  try { list = await invoke('list_instances'); } catch (e) { setStatus(String(e), true); return; }
  if (!list.length) { setStatus('Create an instance first (Library).', true); return; }
  installTarget = { hit, type, list };
  $('#idTitle').textContent = t('Install {0}', [hit.title]);
  const wantVersion = $('#dVersion').value;
  const usable = (i) => type !== 'mod' || i.loader !== 'vanilla';
  $('#idInstance').replaceChildren(...list.map((i) => el('option', {
    value: i.id, disabled: !usable(i),
    textContent: `${i.name} (${i.mc_version} · ${loaderLabel(i)})${usable(i) ? '' : ' – ' + tr('needs a mod loader')}`,
  })));
  const pick = list.find((i) => usable(i) && (!wantVersion || i.mc_version === wantVersion)) || list.find(usable);
  if (pick) $('#idInstance').value = pick.id;
  $('#idWorldWrap').style.display = type === 'datapack' ? 'flex' : 'none';
  $('#installDialog').showModal();
  updateInstallDialog();
}

async function updateInstallDialog() {
  const { type } = installTarget;
  const id = $('#idInstance').value;
  let note = '';
  let ok = !!id && !$('#idInstance').selectedOptions[0].disabled;
  if (!ok) note = 'This instance cannot take this project.';
  if (ok && type === 'datapack') {
    let worlds = [];
    try { worlds = await invoke('list_worlds', { id }); } catch (e) { /* ignore */ }
    if ($('#idInstance').value !== id) return;
    $('#idWorld').replaceChildren(...worlds.map((w) => el('option', { value: w, textContent: w })));
    if (!worlds.length) { ok = false; note = 'This instance has no worlds yet. Start it once and create a world.'; }
  }
  $('#idNote').textContent = tr(note);
  $('#idGo').disabled = !ok;
}
$('#idInstance').onchange = updateInstallDialog;
$('#idCancel').onclick = () => $('#installDialog').close();

$('#idGo').onclick = async () => {
  const { hit, type } = installTarget;
  const id = $('#idInstance').value;
  const world = type === 'datapack' ? $('#idWorld').value : null;
  $('#installDialog').close();
  setStatus(t('Installing {0}…', [hit.title]));
  try {
    const added = await invoke('install_mod', { id, kind: type, world, projectId: hit.project_id });
    const where = names[id] || tr('the instance');
    setStatus(added.length ? t('Installed {0} in {1}', [added.map((m) => m.title).join(', '), where]) : t('{0} is already in {1}', [hit.title, where]));
  } catch (e) { setStatus(t('{0}: {1}', [hit.title, e]), true); }
};

