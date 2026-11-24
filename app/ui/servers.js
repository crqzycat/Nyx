// Servers page: host Minecraft servers (Paper, Purpur, Folia, Fabric, Forge, NeoForge, Vanilla) on this PC.
// The backend is servers.rs. Events: server-status, server-log, server-progress, server-backup.

const SRV = {
  list: [],
  software: [],
  versions: {}, // software id -> versions
  open: null, // id of the server whose page is open
  tab: 'console',
  progress: {}, // id -> { done, total, label }
  creating: null, // { name } while a new server is downloaded
  ip: undefined, // local network address (null = unknown)
  ui: {}, // elements of the open page that are updated from events
  history: [],
  historyAt: -1,
};

const SRV_STATE = {
  stopped: 'Stopped',
  installing: 'Installing…',
  preparing: 'Preparing…',
  starting: 'Starting…',
  running: 'Running',
  stopping: 'Stopping…',
};
// The schedules of the servers (restart at 04:00) use the local time: the backend only knows UTC.
const srvTimezone = () => invoke('server_timezone', { minutes: -new Date().getTimezoneOffset() }).catch(() => {});
srvTimezone();
const srvById = (id) => SRV.list.find((s) => s.id === id);
const srvSoftwareLabel = (id) => (SRV.software.find((x) => x.id === id) || { label: id }).label;
const srvKind = (id) => (SRV.software.find((x) => x.id === id) || {}).kind || '';
const srvMb = (mb) => (mb % 1024 === 0 ? `${mb / 1024} GB` : `${mb} MB`);

async function loadServers() {
  srvTimezone(); // daylight saving time may have changed
  try {
    if (!SRV.software.length) SRV.software = await invoke('server_software');
    SRV.list = await invoke('server_list');
  } catch (e) { setStatus(String(e), true); }
  renderServers();
}

function renderServers() {
  const root = $('#srvRoot');
  if (!root) return;
  SRV.ui = {};
  if (SRV.open && srvById(SRV.open)) renderServerPage(root, srvById(SRV.open));
  else { SRV.open = null; renderServerList(root); }
}

// ---------- small building blocks ----------

function srvBadge(state) {
  return el('span', { className: 'srv-badge ' + state, textContent: SRV_STATE[state] || state });
}

function srvProgressBar(id) {
  const wrap = el('div', { className: 'srv-progress' });
  const bar = el('div', { className: 'srv-bar' }, el('div'));
  const label = el('div', { className: 'note' });
  wrap.append(label, bar);
  wrap.update = () => {
    const q = SRV.progress[id];
    if (!q) { label.textContent = ''; bar.firstChild.style.width = '0'; return; }
    const pct = q.total ? Math.min(100, Math.round((q.done / q.total) * 100)) : 0;
    label.textContent = q.total ? `${q.label} · ${pct}%` : q.label;
    bar.firstChild.style.width = pct + '%';
  };
  wrap.update();
  return wrap;
}

async function srvAction(fn) {
  try { await fn(); } catch (e) { setStatus(String(e), true); }
}

// ---------- list ----------

function renderServerList(root) {
  const head = el('div', { className: 'tab-head' },
    el('h2', { textContent: 'Servers' }),
    el('div', { className: 'actions' },
      el('button', { className: 'm-btn', textContent: '+ From instance', onclick: openInstServer }),
      el('button', { className: 'm-btn', textContent: '+ Modpack server', onclick: openPackServer }),
      el('button', { className: 'primary', textContent: '+ New server', onclick: openNewServer })));
  const note = el('div', { className: 'note', textContent: 'Servers run on this PC. Nyx stops them (and saves the world) when you close the launcher.' });
  note.style.marginBottom = '14px';
  const grid = el('div', { className: 'srv-grid' });
  if (SRV.creating) {
    const c = el('div', { className: 'srv-card' }, el('div', { className: 'srv-name', textContent: SRV.creating.name }),
      el('div', { className: 'note', textContent: 'Downloading the server…' }));
    const pid = Object.keys(SRV.progress).find((k) => !srvById(k));
    if (pid) { const pb = srvProgressBar(pid); SRV.ui.createBar = { pid, pb }; c.append(pb); }
    grid.append(c);
  }
  for (const s of SRV.list) grid.append(srvCard(s));
  if (!SRV.list.length && !SRV.creating) {
    grid.append(el('div', { className: 'srv-empty' },
      el('div', { className: 'srv-empty-title', textContent: 'No servers yet' }),
      el('div', { className: 'note', textContent: 'Create a Paper, Purpur, Fabric, Forge, NeoForge or Vanilla server and play with your friends. Nyx downloads everything, including Java.' }),
      el('div', { className: 'actions', style: 'justify-content:center;margin-top:10px' },
        el('button', { className: 'm-btn', textContent: '+ From instance', onclick: openInstServer }),
        el('button', { className: 'm-btn', textContent: '+ Modpack server', onclick: openPackServer }),
        el('button', { className: 'primary', textContent: '+ New server', onclick: openNewServer }))));
  }
  root.replaceChildren(head, note, grid);
}

function srvCard(s) {
  const sub = `${srvSoftwareLabel(s.software)} ${s.mcVersion} · ${t('Port')} ${s.port}`;
  const card = el('div', { className: 'srv-card', onclick: () => openServer(s.id), oncontextmenu: (e) => { e.preventDefault(); showSrvCtx(e.clientX, e.clientY, s); } },
    el('div', { className: 'srv-top' }, el('div', { className: 'srv-name', textContent: s.name }), srvBadge(s.state)),
    el('div', { className: 'note', textContent: sub }));
  if (s.state === 'running') card.append(el('div', { className: 'note', textContent: s.players.length ? t('{0} players online', [s.players.length]) : 'No players online' }));
  if (s.state === 'installing' || s.state === 'preparing') card.append(srvProgressBar(s.id));
  const start = el('button', {
    className: s.state === 'stopped' ? 'primary' : '',
    textContent: s.state === 'stopped' ? 'Start' : s.state === 'running' ? 'Stop' : '…',
    disabled: !['stopped', 'running'].includes(s.state),
    onclick: (e) => { e.stopPropagation(); srvToggle(s); },
  });
  card.append(el('div', { className: 'srv-actions' }, start, el('button', { textContent: 'Manage', onclick: (e) => { e.stopPropagation(); openServer(s.id); } })));
  return card;
}

async function srvToggle(s) {
  if (s.state === 'stopped') {
    if (!s.eula) { openServer(s.id); setStatus('Accept the Minecraft EULA first', true); return; }
    await srvAction(() => invoke('server_start', { id: s.id }));
  } else if (s.state === 'running' || s.state === 'starting') {
    await srvAction(() => invoke('server_stop', { id: s.id }));
  }
}

async function srvRestart(s) {
  const n = (s.players || []).length;
  if (n && !(await confirmDialog('Restart the server?', t('{0} players are online. They are disconnected.', [n]), 'Restart'))) return;
  await srvAction(async () => {
    await invoke('server_restart', { id: s.id });
    setStatus(t('Restarting {0}…', [s.name]));
  });
}

async function srvDelete(s) {
  if (s.state !== 'stopped') { setStatus('Stop the server first', true); return; }
  if (!(await confirmDialog('Delete server', t('Delete \"{0}\" with its world and all files? This cannot be undone.', [s.name]), 'Delete'))) return;
  await srvAction(async () => {
    await invoke('server_delete', { id: s.id });
    SRV.list = SRV.list.filter((x) => x.id !== s.id);
    SRV.open = null;
    setStatus(t('Deleted \"{0}\"', [s.name]));
    renderServers();
  });
}

// Right click on a server card (same menu element as the instances).
function showSrvCtx(x, y, s) {
  const item = (label, fn, cls = '', disabled = false) => el('button', { className: cls, textContent: label, disabled, onclick: () => { hideCtx(); fn(); } });
  const sep = () => el('div', { className: 'sep' });
  const state = s.state;
  const kind = srvKind(s.software);
  const canToggle = state === 'stopped' || state === 'running';
  const running = state === 'running' || state === 'starting';
  const menu = $('#ctx');
  menu.replaceChildren(
    item(state === 'stopped' ? 'Start' : state === 'running' ? 'Stop' : '…', () => srvToggle(s), '', !canToggle),
    ...(state === 'running' ? [item('Restart', () => srvRestart(s))] : []),
    ...(running || state === 'stopping' ? [item('Force stop', () => srvAction(() => invoke('server_kill', { id: s.id })))] : []),
    sep(),
    item('Open', () => openServer(s.id)),
    item('Console', () => openServer(s.id, 'console')),
    ...(kind ? [item(kind === 'plugins' ? 'Plugins' : 'Mods', () => openServer(s.id, 'content'))] : []),
    item('Backups', () => openServer(s.id, 'backups')),
    item('Settings', () => openServer(s.id, 'settings')),
    sep(),
    item('Create backup now', () => srvAction(async () => {
      setStatus(t('Backing up {0}…', [s.name]));
      const b = await invoke('server_backup_now', { id: s.id });
      setStatus(t('Backup saved ({0})', [fmtSize(b.size)]));
    })),
    item('Open server folder', () => srvAction(() => invoke('server_open_folder', { id: s.id, sub: '' }))),
    item('Copy address', () => navigator.clipboard.writeText(`localhost:${s.port}`).then(() => setStatus('Address copied'))),
    sep(),
    item('Delete', () => srvDelete(s), 'danger-t'));
  menu.hidden = false;
  const r = menu.getBoundingClientRect();
  menu.style.left = Math.max(4, Math.min(x, innerWidth - r.width - 4)) + 'px';
  menu.style.top = Math.max(4, Math.min(y, innerHeight - r.height - 4)) + 'px';
}

// ---------- server from an existing instance ----------
const SINST = { list: [], busy: false };

async function openInstServer() {
  $('#srvInstErr').textContent = '';
  let list = [];
  try { list = await invoke('list_instances'); } catch (e) { setStatus(String(e), true); return; }
  // Quilt does not work on servers
  SINST.list = list.filter((i) => i.loader !== 'quilt');
  if (!SINST.list.length) { setStatus('You have no instance that can become a server yet', true); return; }
  $('#srvInstSel').replaceChildren(...SINST.list.map((i) => el('option', { value: i.id, textContent: `${i.name} (${i.mc_version}, ${loaderLabel(i)})` })));
  const mem = $('#srvInstMem');
  const total = await invoke('system_memory_mb').catch(() => 8192);
  mem.max = String(Math.max(1024, Math.min(32768, Math.floor((total - 2048) / 256) * 256)));
  mem.value = String(Math.min(4096, Number(mem.max)));
  $('#srvInstMemV').textContent = srvMb(Number(mem.value));
  $('#srvInstDialog').showModal();
  srvInstPicked();
}

/// The instance in the list changed: take its name and offer its worlds.
async function srvInstPicked() {
  const id = $('#srvInstSel').value;
  const inst = SINST.list.find((i) => i.id === id);
  if (!inst) return;
  $('#srvInstName').value = inst.name.slice(0, 40);
  $('#srvInstErr').textContent = games[id] ? tr('Stop the instance first, its files are in use') : '';
  const sel = $('#srvInstWorld');
  sel.replaceChildren(el('option', { value: '', textContent: tr('No world (start with a new one)') }));
  let worlds = [];
  try { worlds = await invoke('list_worlds', { id }); } catch (e) { void e; }
  if ($('#srvInstSel').value !== id) return; // another instance was picked in the meantime
  for (const w of worlds) sel.append(el('option', { value: w, textContent: w }));
}

async function createInstServer() {
  if (SINST.busy || SRV.creating) return;
  const instanceId = $('#srvInstSel').value;
  const name = $('#srvInstName').value.trim();
  if (!instanceId) return;
  if (!name) { $('#srvInstErr').textContent = tr('Enter a name for the server'); return; }
  if (games[instanceId]) { $('#srvInstErr').textContent = tr('Stop the instance first, its files are in use'); return; }
  SINST.busy = true;
  const world = $('#srvInstWorld').value || null;
  const memoryMb = Number($('#srvInstMem').value);
  $('#srvInstDialog').close();
  SRV.creating = { name };
  SRV.open = null;
  showTab('servers');
  renderServers();
  try {
    const s = await invoke('server_create_from_instance', { instanceId, name, memoryMb, world });
    SRV.creating = null;
    SRV.progress = {};
    SRV.list = await invoke('server_list');
    const left = (s.skippedMods || []).length;
    setStatus(left ? t('Created "{0}". {1} mods that only work on the client were left out.', [s.name, left]) : t('Created \"{0}\"', [s.name]));
    openServer(s.id);
  } catch (e) {
    SRV.creating = null;
    SRV.progress = {};
    setStatus(String(e), true);
    renderServers();
  }
  SINST.busy = false;
}

// ---------- new server ----------

async function openNewServer() {
  const d = $('#srvNewDialog');
  $('#srvNewErr').textContent = '';
  $('#srvNewName').value = '';
  if (!SRV.software.length) SRV.software = await invoke('server_software').catch(() => []);
  const sel = $('#srvNewSoft');
  sel.replaceChildren(...SRV.software.map((x) => el('option', { value: x.id, textContent: x.label })));
  const mem = $('#srvNewMem');
  const total = await invoke('system_memory_mb').catch(() => 8192);
  mem.max = String(Math.max(1024, Math.min(32768, Math.floor((total - 2048) / 256) * 256)));
  mem.value = String(Math.min(2048, Number(mem.max)));
  $('#srvNewMemV').textContent = srvMb(Number(mem.value));
  d.showModal();
  srvLoadVersions();
}

async function srvLoadVersions() {
  const soft = $('#srvNewSoft').value;
  const info = SRV.software.find((x) => x.id === soft);
  $('#srvNewDesc').textContent = info ? tr(info.description) : '';
  const ver = $('#srvNewVer');
  const btn = $('#srvNewCreate');
  btn.disabled = true;
  ver.replaceChildren(el('option', { textContent: 'Loading…' }));
  try {
    if (!SRV.versions[soft]) SRV.versions[soft] = await invoke('server_versions', { software: soft });
    if ($('#srvNewSoft').value !== soft) return; // changed while loading
    const list = SRV.versions[soft];
    ver.replaceChildren(...list.map((v) => el('option', { value: v, textContent: v })));
    btn.disabled = !list.length;
    if (!list.length) $('#srvNewErr').textContent = tr('No versions found');
  } catch (e) {
    ver.replaceChildren();
    $('#srvNewErr').textContent = String(e);
  }
}

async function createServer() {
  const name = $('#srvNewName').value.trim();
  const software = $('#srvNewSoft').value;
  const version = $('#srvNewVer').value;
  if (!name) { $('#srvNewErr').textContent = tr('Enter a name for the server'); return; }
  $('#srvNewDialog').close();
  SRV.creating = { name };
  SRV.open = null;
  showTab('servers');
  renderServers();
  try {
    const s = await invoke('server_create', { name, software, mcVersion: version, memoryMb: Number($('#srvNewMem').value) });
    SRV.creating = null;
    SRV.progress = {};
    SRV.list = await invoke('server_list');
    setStatus(t('Created \"{0}\"', [s.name]));
    openServer(s.id);
  } catch (e) {
    SRV.creating = null;
    SRV.progress = {};
    setStatus(String(e), true);
    renderServers();
  }
}

// ---------- server page ----------

async function openServer(id, tab = 'console') {
  SRV.open = id;
  SRV.tab = tab;
  SRV.history = [];
  SRV.historyAt = -1;
  SRV.updates = {};
  if (SRV.ip === undefined) SRV.ip = await invoke('server_local_ip').catch(() => null);
  try { Object.assign(srvById(id) || {}, await invoke('server_get', { id })); } catch (e) { setStatus(String(e), true); }
  renderServers();
}

function closeServer() {
  SRV.open = null;
  renderServers();
}

function renderServerPage(root, s) {
  const ui = SRV.ui;
  ui.title = el('h2', { textContent: s.name });
  ui.title.style.margin = '0';
  ui.badge = el('span');
  ui.players = el('div', { className: 'note' });
  ui.buttons = el('div', { className: 'actions' });
  ui.progress = el('div');
  ui.eula = el('div');
  const back = el('button', { className: 'm-btn', textContent: '← Servers', onclick: closeServer });
  const info = el('div', { className: 'dh-info' },
    el('div', { className: 'srv-top', style: 'justify-content:flex-start;gap:12px' }, ui.title, ui.badge),
    el('div', { className: 'note', textContent: `${srvSoftwareLabel(s.software)} ${s.mcVersion}${s.build ? ' · ' + (['fabric', 'forge', 'neoforge'].includes(s.software) ? 'Loader ' : 'Build ') + s.build : ''}` }),
    ui.players);
  const head = el('div', { className: 'srv-head' }, back, info, ui.buttons);

  const tabs = el('div', { className: 'm-chips' });
  const body = el('div', { className: 'srv-body' });
  ui.tabs = tabs;
  ui.body = body;
  const kind = srvKind(s.software);
  const tabList = [['console', 'Console'], ...(kind ? [['content', kind === 'plugins' ? 'Plugins' : 'Mods']] : []), ['backups', 'Backups'], ['settings', 'Settings'], ['files', 'Files']];
  for (const [k, label] of tabList) {
    const b = el('button', { className: 'm-chip' + (SRV.tab === k ? ' active' : ''), textContent: label, onclick: () => { SRV.tab = k; renderServerBody(); } });
    b.dataset.k = k;
    tabs.append(b);
  }
  root.replaceChildren(head, ui.progress, ui.eula, srvConnectCard(s), tabs, body);
  refreshServerPage();
  renderServerBody();
}

function srvConnectCard(s) {
  const port = s.port;
  const row = (label, value, hint) => {
    const copy = el('button', { className: 'm-btn', textContent: 'Copy', onclick: () => navigator.clipboard.writeText(value).then(() => setStatus('Address copied')) });
    return el('div', { className: 'srv-conn-row' }, el('div', {}, el('div', { textContent: label }), hint ? el('div', { className: 'note', textContent: hint }) : ''),
      el('code', { textContent: value }), copy);
  };
  const box = el('div', { className: 'panel srv-conn' }, el('h3', { textContent: 'Connect' }));
  box.style.maxWidth = 'none';
  box.append(row('On this PC', `localhost:${port}`));
  if (SRV.ip) box.append(row('In your home network', `${SRV.ip}:${port}`, 'For friends on the same Wi-Fi or network.'));
  box.append(el('div', { className: 'note', textContent: t('Friends on the internet need port {0} (TCP) forwarded to this PC in your router, then they connect to your public IP address. Windows may ask once to allow Java through the firewall: allow it.', [port]) }));
  return box;
}

/// Updates everything that depends on the state of the server (called again for every status event).
function refreshServerPage() {
  const ui = SRV.ui;
  const s = srvById(SRV.open);
  if (!s || !ui.badge) return;
  const badge = srvBadge(s.state);
  ui.badge.replaceWith(badge);
  ui.badge = badge;
  ui.players.textContent = s.state === 'running' ? (s.players.length ? `${t('{0} players online', [s.players.length])}: ${s.players.join(', ')}` : tr('No players online')) : '';

  const btns = [];
  if (s.state === 'stopped') btns.push(el('button', { className: 'play', textContent: 'Start', onclick: () => srvToggle(s) }));
  else if (s.state === 'running' || s.state === 'starting') btns.push(el('button', { className: 'danger', textContent: 'Stop', onclick: () => srvToggle(s) }));
  if (s.state === 'running') btns.push(el('button', { textContent: 'Restart', title: 'Stops the server, backs up the world if that is switched on (Backups tab) and starts it again', onclick: () => srvRestart(s) }));
  else if (s.state === 'stopping') btns.push(el('button', { className: 'danger', textContent: 'Force stop', onclick: () => srvAction(() => invoke('server_kill', { id: s.id })) }));
  else btns.push(el('button', { textContent: 'Please wait…', disabled: true }));
  if (s.state === 'starting' || s.state === 'running') btns.push(el('button', { textContent: 'Force stop', onclick: () => srvAction(() => invoke('server_kill', { id: s.id })) }));
  ui.buttons.replaceChildren(...btns);

  ui.progress.replaceChildren();
  if (s.state === 'installing' || s.state === 'preparing') ui.progress.append(srvProgressBar(s.id));

  ui.eula.replaceChildren();
  if (!s.eula) {
    const accept = el('button', { className: 'primary', textContent: 'I accept the EULA', onclick: async () => {
      await srvAction(async () => { await invoke('server_eula', { id: s.id, accept: true }); s.eula = true; refreshServerPage(); setStatus('EULA accepted'); });
    } });
    const link = el('button', { className: 'link', textContent: 'Read the EULA', onclick: () => invoke('open_url', { url: 'https://www.minecraft.net/en-us/eula' }).catch((e) => setStatus(String(e), true)) });
    ui.eula.append(el('div', { className: 'm-banner', style: 'display:flex' }, el('div', { style: 'flex:1', textContent: 'To run a Minecraft server you have to accept the Minecraft EULA of Mojang.' }), link, accept));
  }
  if (ui.send) { ui.send.disabled = !['running', 'starting'].includes(s.state); ui.cmd.disabled = ui.send.disabled; }
  srvFillChips(s);
  if (ui.refreshBackups) ui.refreshBackups(); // "Put back" only works while the server is stopped
}

function renderServerBody() {
  const ui = SRV.ui;
  ui.tabs.querySelectorAll('.m-chip').forEach((b) => b.classList.toggle('active', b.dataset.k === SRV.tab));
  ui.send = ui.cmd = ui.log = ui.chips = ui.cmdBtns = ui.backupList = ui.backupStatus = ui.refreshBackups = null;
  const s = srvById(SRV.open);
  if (SRV.tab === 'console') renderServerConsole(ui.body, s);
  else if (SRV.tab === 'content') renderServerContent(ui.body, s);
  else if (SRV.tab === 'backups') renderServerBackups(ui.body, s);
  else if (SRV.tab === 'settings') renderServerSettings(ui.body, s);
  else renderServerFiles(ui.body, s);
}

// ---------- console ----------

function srvLine(line) {
  const d = document.createElement('div');
  d.textContent = line;
  if (line.startsWith('[Nyx]')) d.className = 'nyx';
  else if (line.startsWith('> ')) d.className = 'cmd';
  else if (/\bERROR\b|Exception|FATAL/.test(line)) d.className = 'err';
  else if (/\bWARN\b/.test(line)) d.className = 'warn';
  return d;
}

function srvAppendLog(line) {
  const log = SRV.ui.log;
  if (!log) return;
  const atEnd = log.scrollHeight - log.scrollTop - log.clientHeight < 40;
  log.append(srvLine(line));
  while (log.childElementCount > 2000) log.firstChild.remove();
  if (atEnd) log.scrollTop = log.scrollHeight;
}

// Buttons under the console: they put the start of a command into the input field, you finish and send it.
const SRV_CMDS = [
  ['/op', 'op ', 'Make a player an operator'],
  ['/deop', 'deop ', 'Take the operator rights away'],
  ['/whitelist add', 'whitelist add ', 'Let a player join when the whitelist is on'],
  ['/whitelist remove', 'whitelist remove ', 'Remove a player from the whitelist'],
  ['/whitelist list', 'whitelist list', 'Show who is on the whitelist'],
  ['/gamemode survival', 'gamemode survival ', 'Set the game mode of a player'],
  ['/gamemode creative', 'gamemode creative ', 'Set the game mode of a player'],
  ['/gamemode adventure', 'gamemode adventure ', 'Set the game mode of a player'],
  ['/gamemode spectator', 'gamemode spectator ', 'Set the game mode of a player'],
  ['/kick', 'kick ', 'Remove a player from the server'],
  ['/ban', 'ban ', 'Ban a player'],
  ['/say', 'say ', 'Send a message to all players'],
];

/// The players who are online: a click adds the name to the command. The buttons only work while the server runs.
function srvFillChips(s) {
  const ui = SRV.ui;
  if (!ui.chips) return;
  const on = ['running', 'starting'].includes(s.state);
  (ui.cmdBtns || []).forEach((b) => { b.disabled = !on; });
  ui.chips.replaceChildren(...(on ? (s.players || []) : []).map((name) => el('button', {
    className: 'm-chip', textContent: name, title: 'Add the name to the command',
    onclick: () => { ui.cmd.value = `${ui.cmd.value.trimEnd()} ${name} `.trimStart(); ui.cmd.focus(); },
  })));
}

async function renderServerConsole(body, s) {
  const log = el('div', { className: 'srv-log' });
  const cmd = el('input', { placeholder: 'Command, for example: op YourName', spellcheck: false, autocomplete: 'off' });
  const send = el('button', { className: 'primary', textContent: 'Send' });
  const doSend = async () => {
    const line = cmd.value.trim();
    if (!line) return;
    SRV.history.push(line);
    SRV.historyAt = SRV.history.length;
    cmd.value = '';
    await srvAction(() => invoke('server_command', { id: s.id, line }));
  };
  send.onclick = doSend;
  cmd.onkeydown = (e) => {
    if (e.key === 'Enter') { e.preventDefault(); doSend(); }
    else if (e.key === 'ArrowUp' && SRV.history.length) { e.preventDefault(); SRV.historyAt = Math.max(0, SRV.historyAt - 1); cmd.value = SRV.history[SRV.historyAt] || ''; }
    else if (e.key === 'ArrowDown' && SRV.history.length) { e.preventDefault(); SRV.historyAt = Math.min(SRV.history.length, SRV.historyAt + 1); cmd.value = SRV.history[SRV.historyAt] || ''; }
  };
  SRV.ui.log = log; SRV.ui.cmd = cmd; SRV.ui.send = send;
  SRV.ui.cmdBtns = SRV_CMDS.map(([label, text, tip]) => el('button', {
    className: 'm-chip', textContent: label, title: tip,
    onclick: () => { cmd.value = text; cmd.focus(); cmd.setSelectionRange(text.length, text.length); },
  }));
  SRV.ui.chips = el('div', { className: 'srv-players' });
  body.replaceChildren(log, el('div', { className: 'srv-cmdbtns' }, ...SRV.ui.cmdBtns), SRV.ui.chips, el('div', { className: 'srv-cmdrow' }, cmd, send));
  try {
    const lines = await invoke('server_console', { id: s.id });
    if (SRV.ui.log !== log) return;
    log.replaceChildren(...lines.slice(-2000).map(srvLine));
    if (!lines.length) log.append(el('div', { className: 'nyx', textContent: tr('The console is empty. Start the server to see its output.') }));
    log.scrollTop = log.scrollHeight;
  } catch (e) { setStatus(String(e), true); }
  refreshServerPage();
}

// ---------- plugins and mods (Modrinth) ----------

async function renderServerContent(body, s) {
  const kind = srvKind(s.software);
  const plugins = kind === 'plugins';
  const list = el('div', { className: 'list' });
  const updBtn = el('button', { textContent: 'Check for updates' });
  const addBtn = el('button', { className: 'primary', textContent: plugins ? '+ Add plugins' : '+ Add mods', onclick: () => openSrvAdd(s) });
  const note = el('div', { className: 'note', textContent: plugins
    ? 'Plugins come from Modrinth. Restart the server after installing or updating to load them.'
    : 'Mods come from Modrinth. Restart the server after installing or updating to load them. Players need the same client mods.' });
  body.replaceChildren(el('div', { className: 'actions' }, addBtn, updBtn), note, list);
  const draw = (items) => {
    if (SRV.ui.body !== body || SRV.tab !== 'content') return;
    list.replaceChildren();
    if (!items.length) { list.append(el('div', { className: 'm-empty', textContent: plugins ? 'No plugins yet. Add some from Modrinth.' : 'No mods yet. Add some from Modrinth.' })); return; }
    for (const c of items) {
      const upd = c.project_id && SRV.updates[c.project_id];
      const sub = c.manual ? tr('Added by hand') : [c.version_number, c.file, c.dependency ? tr('needed by another project') : ''].filter(Boolean).join(' · ');
      const btns = [];
      if (upd) btns.push(el('button', { className: 'primary small', textContent: t('Update to {0}', [upd]), onclick: () => srvAction(async () => {
        setStatus(t('Updating {0}…', [c.title]));
        await invoke('server_content_install', { id: s.id, projectId: c.project_id, anyVersion: true });
        delete SRV.updates[c.project_id];
        setStatus(t('{0} updated', [c.title]));
        renderServerBody();
      }) }));
      btns.push(el('button', { className: 'danger small', textContent: 'Remove', onclick: async () => {
        if (s.state !== 'stopped') { setStatus('Stop the server first: its files are in use', true); return; }
        if (!(await confirmDialog('Remove', t('Remove \"{0}\" from this server?', [c.title]), 'Remove'))) return;
        await srvAction(async () => { await invoke('server_content_remove', { id: s.id, file: c.file }); setStatus(t('Removed \"{0}\"', [c.title])); renderServerBody(); });
      } }));
      list.append(el('div', { className: 'item' }, icon(c.icon_url || null),
        el('div', { className: 'grow' }, el('div', { className: 't', textContent: c.title }), el('div', { className: 'd', textContent: sub })), ...btns));
    }
  };
  updBtn.onclick = () => srvAction(async () => {
    updBtn.disabled = true;
    setStatus('Checking for updates…');
    try {
      const found = await invoke('server_content_updates', { id: s.id });
      SRV.updates = Object.fromEntries(found.map((u) => [u.project_id, u.version_number]));
      setStatus(found.length ? t('{0} updates available', [found.length]) : 'Everything is up to date');
      draw(await invoke('server_content_list', { id: s.id }));
    } finally { updBtn.disabled = false; }
  });
  try { draw(await invoke('server_content_list', { id: s.id })); } catch (e) { setStatus(String(e), true); }
}

const SADD = { s: null, installed: new Set(), busy: new Set(), btns: new Map(), timer: null };
const srvAddFeed = createFeed({
  fetchPage: (page) => invoke('server_content_search', { id: SADD.s.id, query: $('#srvAddSearch').value.trim(), offset: (page - 1) * PAGE, anyVersion: $('#srvAddAny').checked }),
  render: (f, from) => renderSrvAdd(from),
});

async function openSrvAdd(s) {
  SADD.s = s;
  SADD.btns = new Map();
  SADD.installed = new Set();
  const plugins = srvKind(s.software) === 'plugins';
  $('#srvAddTitle').textContent = t(plugins ? 'Add plugins to {0}' : 'Add mods to {0}', [s.name]);
  $('#srvAddSearch').value = '';
  $('#srvAddAny').checked = false;
  $('#srvAddDialog').showModal();
  try { (await invoke('server_content_list', { id: s.id })).forEach((c) => c.project_id && SADD.installed.add(c.project_id)); } catch (e) { void e; }
  srvAddFeed.reset();
}

function srvAddLabel(pid) {
  return SADD.installed.has(pid) ? 'Installed' : SADD.busy.has(pid) ? 'Installing…' : 'Install';
}

function renderSrvAdd(from = 0) {
  const f = srvAddFeed;
  const box = $('#srvAddResults');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#srvAddPager').replaceChildren(); return; }
  f.begin(box, from);
  if (from === 0) SADD.btns = new Map();
  if (f.loaded && !f.hits.length) box.append(noteEl('Nothing found.'));
  for (const h of f.hits.slice(from)) {
    const label = srvAddLabel(h.project_id);
    const btn = el('button', { className: 'primary small', textContent: label, disabled: label !== 'Install' });
    btn.onclick = () => srvAddInstall(h);
    SADD.btns.set(h.project_id, btn);
    box.append(el('div', { className: 'item' }, icon(h.icon_url),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: h.title }),
        el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) }),
        el('div', { className: 'd', textContent: h.description })),
      btn));
  }
  f.finish(box, $('#srvAddPager'));
}

function srvAddRefresh(pid) {
  const b = SADD.btns.get(pid);
  if (!b) return;
  const l = srvAddLabel(pid);
  b.textContent = tr(l);
  b.disabled = l !== 'Install';
}

async function srvAddInstall(h) {
  const s = SADD.s;
  if (SADD.busy.has(h.project_id)) return;
  SADD.busy.add(h.project_id);
  srvAddRefresh(h.project_id);
  setStatus(t('Installing {0}…', [h.title]));
  try {
    const added = await invoke('server_content_install', { id: s.id, projectId: h.project_id, anyVersion: $('#srvAddAny').checked });
    added.forEach((c) => SADD.installed.add(c.project_id));
    const names = added.map((c) => c.title).join(', ');
    const unlisted = added.filter((c) => c.exact === false).map((c) => c.title);
    if (unlisted.length) setStatus(t('Installed {0}. {1} not listed for Minecraft {2}, it may not work.', [names, unlisted.join(', '), s.mcVersion]), true);
    else setStatus(s.state === 'stopped' ? t('Installed {0}', [names]) : t('Installed {0}. Restart the server to load it.', [names]));
    added.forEach((c) => srvAddRefresh(c.project_id));
    if (SRV.open === s.id && SRV.tab === 'content') renderServerBody();
  } catch (e) {
    setStatus(t('{0}: {1}', [h.title, e]), true);
  }
  SADD.busy.delete(h.project_id);
  srvAddRefresh(h.project_id);
}

$('#srvAddAny').onchange = () => srvAddFeed.reset();
$('#srvAddClose').onclick = () => $('#srvAddDialog').close();
$('#srvAddSearch').oninput = () => { clearTimeout(SADD.timer); SADD.timer = setTimeout(() => srvAddFeed.reset(), 300); };

// ---------- server from a modpack ----------

const SPACK = { busy: false, timer: null };
const srvPackFeed = createFeed({
  fetchPage: (page) => invoke('server_modpack_search', { query: $('#srvPackSearch').value.trim(), offset: (page - 1) * PAGE }),
  render: (f, from) => renderSrvPack(from),
});

async function openPackServer() {
  const mem = $('#srvPackMem');
  const total = await invoke('system_memory_mb').catch(() => 8192);
  mem.max = String(Math.max(1024, Math.min(32768, Math.floor((total - 2048) / 256) * 256)));
  mem.value = String(Math.min(4096, Number(mem.max)));
  $('#srvPackMemV').textContent = srvMb(Number(mem.value));
  $('#srvPackSearch').value = '';
  $('#srvPackDialog').showModal();
  srvPackFeed.reset();
}

function renderSrvPack(from = 0) {
  const f = srvPackFeed;
  const box = $('#srvPackResults');
  if (f.error && !f.hits.length) { box.replaceChildren(noteEl(f.error)); $('#srvPackPager').replaceChildren(); return; }
  f.begin(box, from);
  if (f.loaded && !f.hits.length) box.append(noteEl('Nothing found.'));
  for (const h of f.hits.slice(from)) {
    const btn = el('button', { className: 'primary small', textContent: 'Create server', onclick: () => createPackServer(h) });
    box.append(el('div', { className: 'item' }, icon(h.icon_url),
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: h.title }),
        el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) }),
        el('div', { className: 'd', textContent: h.description })),
      btn));
  }
  f.finish(box, $('#srvPackPager'));
}

async function createPackServer(h) {
  if (SPACK.busy || SRV.creating) return;
  SPACK.busy = true;
  const memoryMb = Number($('#srvPackMem').value);
  $('#srvPackDialog').close();
  SRV.creating = { name: h.title };
  SRV.open = null;
  showTab('servers');
  renderServers();
  try {
    const s = await invoke('server_create_modpack', { projectId: h.project_id, name: h.title.slice(0, 40), memoryMb });
    SRV.creating = null;
    SRV.progress = {};
    SRV.list = await invoke('server_list');
    setStatus(t('Created \"{0}\"', [s.name]));
    openServer(s.id);
  } catch (e) {
    SRV.creating = null;
    SRV.progress = {};
    setStatus(String(e), true);
    renderServers();
  }
  SPACK.busy = false;
}

$('#srvPackClose').onclick = () => $('#srvPackDialog').close();
$('#srvPackMem').oninput = () => { $('#srvPackMemV').textContent = srvMb(Number($('#srvPackMem').value)); };
$('#srvPackSearch').oninput = () => { clearTimeout(SPACK.timer); SPACK.timer = setTimeout(() => srvPackFeed.reset(), 300); };

// ---------- settings ----------

const SRV_PROPS = [
  ['motd', 'text', 'Message in the server list'],
  ['server-port', 'number', 'Port'],
  ['max-players', 'number', 'Max players'],
  ['gamemode', ['survival', 'creative', 'adventure', 'spectator'], 'Game mode'],
  ['difficulty', ['peaceful', 'easy', 'normal', 'hard'], 'Difficulty'],
  ['view-distance', 'number', 'View distance (chunks)'],
  ['pvp', 'bool', 'Players can fight each other (PvP)'],
  ['white-list', 'bool', 'Whitelist (only listed players can join)'],
  ['online-mode', 'bool', 'Check player accounts (online mode)'],
  ['allow-flight', 'bool', 'Allow flying (needed by some mods)'],
];
const SRV_PROP_DEFAULTS = { motd: 'A Minecraft Server', 'server-port': '25565', 'max-players': '20', gamemode: 'survival', difficulty: 'easy', 'view-distance': '10', pvp: 'true', 'white-list': 'false', 'online-mode': 'true', 'allow-flight': 'false' };

async function renderServerSettings(body, s) {
  const fields = {};
  const row = (label, input, note) => {
    const l = el('label', { className: 'srv-field' }, el('span', { textContent: label }), input);
    if (note) l.append(el('div', { className: 'note', textContent: note }));
    return l;
  };
  const props = await invoke('server_properties', { id: s.id }).catch(() => ({}));
  if (!SRV.ui.body || SRV.tab !== 'settings') return;
  const value = (k) => (props[k] !== undefined ? props[k] : SRV_PROP_DEFAULTS[k]);

  // --- general
  const general = el('div', { className: 'panel' }, el('h3', { textContent: 'Server' }));
  general.style.maxWidth = 'none';
  const name = el('input', { value: s.name, maxLength: 40 });
  general.append(row('Name', name));
  for (const [k, kind, label] of SRV_PROPS) {
    let input;
    if (kind === 'bool') {
      input = el('label', { className: 'switch' }, el('input', { type: 'checkbox', checked: String(value(k)) === 'true' }), el('span', { className: 'slider' }));
      fields[k] = () => String(input.firstChild.checked);
    } else if (Array.isArray(kind)) {
      input = el('select', {}, ...kind.map((o) => el('option', { value: o, textContent: o })));
      input.value = kind.includes(value(k)) ? value(k) : kind[0];
      fields[k] = () => input.value;
    } else {
      input = el('input', { type: kind === 'number' ? 'number' : 'text', value: value(k) });
      fields[k] = () => input.value;
    }
    const note = k === 'online-mode' ? 'Turn this off only for a private network or behind a proxy: anyone could then join with any name.' : null;
    general.append(row(label, input, note));
  }

  // --- performance
  const perf = el('div', { className: 'panel' }, el('h3', { textContent: 'Performance and Java' }));
  perf.style.maxWidth = 'none';
  const total = await invoke('system_memory_mb').catch(() => 8192);
  const max = Math.max(1024, Math.min(32768, Math.floor((total - 2048) / 256) * 256));
  const mem = el('input', { type: 'range', min: '512', max: String(Math.max(max, s.memoryMb)), step: '256', value: String(s.memoryMb) });
  const memV = el('span', { textContent: srvMb(s.memoryMb) });
  mem.oninput = () => { memV.textContent = srvMb(Number(mem.value)); };
  perf.append(el('label', { className: 'srv-field' }, el('span', {}, 'Memory: ', memV), mem));
  const javaPath = el('input', { value: s.javaPath, placeholder: 'Automatic (Nyx picks or downloads the right Java)' });
  const jvm = el('input', { value: s.extraArgs, placeholder: 'Extra Java options, optional', spellcheck: false });
  perf.append(row('Java executable', javaPath), row('Java options', jvm, 'Only for experts. Options start with -, for example -XX:+UseZGC.'));

  const save = el('button', { className: 'primary', textContent: 'Save', onclick: () => srvAction(async () => {
    const values = {};
    for (const k of Object.keys(fields)) values[k] = fields[k]();
    await invoke('server_set_properties', { id: s.id, values });
    const upd = await invoke('server_update', { id: s.id, name: name.value, memoryMb: Number(mem.value), javaPath: javaPath.value, extraArgs: jvm.value });
    Object.assign(s, upd);
    SRV.ui.title.textContent = s.name;
    setStatus(s.state === 'stopped' ? 'Saved' : 'Saved. The changes apply the next time the server starts.');
  }) });

  // --- version
  const ver = el('div', { className: 'panel' }, el('h3', { textContent: 'Minecraft version' }));
  ver.style.maxWidth = 'none';
  const vsel = el('select', {}, el('option', { textContent: 'Loading…' }));
  const vbtn = el('button', { textContent: 'Change version', disabled: true });
  ver.append(el('div', { className: 'note', textContent: 'Worlds and settings stay. Back up your world first: going back to an older version can damage it.' }),
    el('div', { className: 'actions' }, vsel, vbtn));
  (async () => {
    try {
      if (!SRV.versions[s.software]) SRV.versions[s.software] = await invoke('server_versions', { software: s.software });
      const list = SRV.versions[s.software];
      vsel.replaceChildren(...list.map((v) => el('option', { value: v, textContent: v })));
      vsel.value = list.includes(s.mcVersion) ? s.mcVersion : (list[0] || '');
      vbtn.disabled = !list.length;
    } catch (e) { vsel.replaceChildren(el('option', { textContent: String(e) })); }
  })();
  vbtn.onclick = async () => {
    if (s.state !== 'stopped') { setStatus('Stop the server first', true); return; }
    if (vsel.value === s.mcVersion) { setStatus('This version is already installed'); return; }
    if (!(await confirmDialog('Change version', t('Change \"{0}\" to Minecraft {1}? Make a backup of the world first.', [s.name, vsel.value]), 'Change'))) return;
    await srvAction(async () => {
      Object.assign(s, await invoke('server_change_version', { id: s.id, mcVersion: vsel.value }));
      SRV.progress = {};
      setStatus(t('{0} now uses Minecraft {1}', [s.name, s.mcVersion]));
      renderServers();
    });
  };

  // --- danger
  const danger = el('div', { className: 'panel' }, el('h3', { textContent: 'Delete' }));
  danger.style.maxWidth = 'none';
  danger.append(el('div', { className: 'note', textContent: 'Deletes the server with its world and all files for good.' }),
    el('div', {}, el('button', { className: 'danger', textContent: 'Delete server', onclick: () => srvDelete(s) })));

  const wrap = el('div', { className: 'srv-settings' }, general, perf, el('div', { className: 'actions' }, save), ver, danger);
  body.replaceChildren(wrap);
}

// ---------- backups ----------

const SRV_BACKUP_LABELS = { manual: 'Manual', auto: 'Automatic', restart: 'Before a restart', safety: 'Before putting a backup back' };
const SRV_BACKUP_INTERVALS = [[0, 'Off'], [1, 'Every hour'], [3, 'Every 3 hours'], [6, 'Every 6 hours'], [12, 'Every 12 hours'], [24, 'Every day']];

async function renderServerBackups(body, s) {
  const ui = SRV.ui;
  const row = (label, input, note) => {
    const l = el('label', { className: 'srv-field' }, el('span', { textContent: label }), input);
    if (note) l.append(el('div', { className: 'note', textContent: note }));
    return l;
  };
  const switchOf = (on) => el('label', { className: 'switch' }, el('input', { type: 'checkbox', checked: on }), el('span', { className: 'slider' }));

  // --- the backups
  const status = el('div', { className: 'note' });
  const list = el('div', { className: 'srv-backups' });
  ui.backupList = list;
  ui.backupStatus = status;
  const refresh = async () => {
    let items = [];
    try { items = await invoke('server_backups', { id: s.id }); } catch (e) { setStatus(String(e), true); }
    if (ui.backupList !== list) return;
    const stopped = srvById(s.id).state === 'stopped';
    list.replaceChildren(...(items.length ? items.map((b) => {
      const when = new Date(b.time * 1000).toLocaleString();
      const restore = el('button', { textContent: 'Put back', disabled: !stopped, title: stopped ? '' : tr('Stop the server first'), onclick: async () => {
        if (!(await confirmDialog('Put this backup back?', t('The world of \"{0}\" is replaced by the backup from {1}. The world as it is now is backed up first.', [s.name, when]), 'Put back'))) return;
        await srvAction(async () => {
          status.textContent = tr('Putting the backup back…');
          try { await invoke('server_backup_restore', { id: s.id, name: b.name }); setStatus(t('The backup from {0} is back in {1}', [when, s.name])); } finally { status.textContent = ''; }
          await refresh();
        });
      } });
      const del = el('button', { className: 'danger', textContent: 'Delete', onclick: async () => {
        if (!(await confirmDialog('Delete backup', t('Delete the backup from {0}?', [when]), 'Delete'))) return;
        await srvAction(async () => { await invoke('server_backup_delete', { id: s.id, name: b.name }); await refresh(); });
      } });
      return el('div', { className: 'srv-file' },
        el('div', {}, el('div', { textContent: when }), el('div', { className: 'note', textContent: `${tr(SRV_BACKUP_LABELS[b.label] || b.label)} · ${fmtSize(b.size)}` })),
        el('div', { className: 'actions' }, restore, del));
    }) : [el('div', { className: 'note', textContent: 'No backups yet.' })]));
  };
  ui.refreshBackups = refresh;
  const now = el('button', { className: 'primary', textContent: 'Back up now' });
  now.onclick = () => srvAction(async () => {
    now.disabled = true;
    try { const b = await invoke('server_backup_now', { id: s.id }); setStatus(t('Backup saved ({0})', [fmtSize(b.size)])); } finally { now.disabled = false; }
    await refresh();
  });
  const folder = el('button', { textContent: 'Open folder', onclick: () => srvAction(() => invoke('server_open_folder', { id: s.id, sub: 'backups' })) });
  const backups = el('div', { className: 'panel' }, el('h3', { textContent: 'Backups' }),
    el('div', { className: 'note', textContent: 'A zip of the world (with Nether and End). A running server is saved and paused for a moment while the files are copied, so the backup is consistent and nobody notices.' }),
    el('div', { className: 'actions' }, now, folder), status, list);
  backups.style.maxWidth = 'none';

  // --- automatic
  const b = s.backup || { onRestart: true, intervalHours: 0, keep: 5, restartAt: '', restartWarn: true };
  const onRestart = switchOf(b.onRestart);
  const interval = el('select', {}, ...SRV_BACKUP_INTERVALS.map(([v, l]) => el('option', { value: String(v), textContent: tr(l) })));
  interval.value = SRV_BACKUP_INTERVALS.some(([v]) => v === b.intervalHours) ? String(b.intervalHours) : '0';
  const keep = el('input', { type: 'number', min: '1', max: '100', value: String(b.keep) });
  const at = el('input', { type: 'time', value: b.restartAt });
  const warn = switchOf(b.restartWarn);
  const auto = el('div', { className: 'panel' }, el('h3', { textContent: 'Automatic' }),
    row('Back up before every restart', onRestart, 'For the Restart button and the daily restart. The world is saved after the server has stopped, before it starts again.'),
    row('Back up while the server runs', interval, 'Only while it runs. Nyx has to be open.'),
    row('Keep the last backups', keep, 'Older automatic backups are deleted. Backups you made by hand stay until you delete them.'),
    row('Restart every day at', at, 'Empty means no daily restart. It only happens while Nyx is open and the server runs.'),
    row('Warn the players a minute before', warn));
  auto.style.maxWidth = 'none';
  const save = el('button', { className: 'primary', textContent: 'Save', onclick: () => srvAction(async () => {
    const upd = await invoke('server_set_backup', { id: s.id, values: {
      onRestart: onRestart.firstChild.checked, intervalHours: Number(interval.value), keep: Number(keep.value),
      restartAt: at.value, restartWarn: warn.firstChild.checked,
    } });
    Object.assign(s, upd);
    setStatus('Saved');
  }) });

  body.replaceChildren(el('div', { className: 'srv-settings' }, backups, auto, el('div', { className: 'actions' }, save)));
  refresh();
}

// ---------- files ----------

function renderServerFiles(body, s) {
  const open = (sub) => srvAction(() => invoke('server_open_folder', { id: s.id, sub }));
  const kind = srvKind(s.software);
  const items = [
    ['Server folder', 'Everything: server files, server.properties, world, logs.', ''],
    ...(kind === 'plugins' ? [['Plugins folder', 'Drop plugin .jar files here and restart the server.', 'plugins']] : []),
    ...(kind === 'mods' ? [['Mods folder', 'Drop mod .jar files here and restart the server. Players need the same mods.', 'mods']] : []),
    ['World folder', 'The world save. The Backups tab makes zip backups of it.', 'world'],
    ['Backups folder', 'The zip files of the world backups.', 'backups'],
    ['Logs folder', 'latest.log and older logs.', 'logs'],
  ];
  body.replaceChildren(el('div', { className: 'srv-files' }, ...items.map(([title, text, sub]) =>
    el('div', { className: 'srv-file' }, el('div', {}, el('div', { textContent: title }), el('div', { className: 'note', textContent: text })),
      el('button', { textContent: 'Open', onclick: () => open(sub) })))));
}

// ---------- events ----------

listen('server-status', (e) => {
  const { id, state, players, message, error, crashed, code } = e.payload;
  const s = srvById(id);
  if (s) {
    const was = s.state;
    s.state = state;
    s.players = players || [];
    if (state === 'stopped' || state === 'running') { SRV.progress = Object.fromEntries(Object.entries(SRV.progress).filter(([k]) => k !== id)); }
    if (state === 'running' && was !== 'running') setStatus(t('{0} is running', [s.name]));
    if (state === 'stopped' && was !== 'stopped') {
      if (error && message) setStatus(t('{0}: {1}', [s.name, message]), true);
      else if (crashed) setStatus(t('{0} crashed (exit code {1}). See the console.', [s.name, code === null || code === undefined ? '?' : code]), true);
      else setStatus(t('{0} stopped', [s.name]));
    }
  }
  if (currentTab !== 'servers') return;
  if (SRV.open === id) refreshServerPage();
  else if (!SRV.open) renderServers();
});

listen('server-log', (e) => {
  if (SRV.open === e.payload.id && currentTab === 'servers') srvAppendLog(e.payload.line);
});

listen('server-progress', (e) => {
  const { id, done, total, label } = e.payload;
  SRV.progress[id] = { done, total, label };
  if (currentTab !== 'servers') return;
  if (SRV.open === id) {
    const bar = SRV.ui.progress && SRV.ui.progress.firstChild;
    if (bar && bar.update) bar.update();
    else refreshServerPage();
  } else if (!SRV.open) {
    const cb = SRV.ui.createBar;
    if (cb && cb.pid === id) cb.pb.update();
    else if (SRV.creating && !srvById(id)) renderServers();
    else document.querySelectorAll('.srv-card .srv-progress').forEach((n) => n.update && n.update());
  }
});

// A backup started, ended or failed (also when Nyx made it on its own: schedule, restart)
listen('server-backup', (e) => {
  const { id, state, message } = e.payload;
  const s = srvById(id);
  if (state === 'error' && message) setStatus(t('Backup of {0} failed: {1}', [s ? s.name : id, message]), true);
  if (SRV.open !== id || currentTab !== 'servers') return;
  const ui = SRV.ui;
  if (ui.backupStatus) ui.backupStatus.textContent = state === 'start' ? tr('Backing up…') : '';
  if (state !== 'start' && ui.refreshBackups) ui.refreshBackups();
});

$('#srvNewSoft').onchange = srvLoadVersions;
$('#srvNewMem').oninput = () => { $('#srvNewMemV').textContent = srvMb(Number($('#srvNewMem').value)); };
$('#srvNewCancel').onclick = () => $('#srvNewDialog').close();
$('#srvInstSel').onchange = srvInstPicked;
$('#srvInstMem').oninput = () => { $('#srvInstMemV').textContent = srvMb(Number($('#srvInstMem').value)); };
$('#srvInstCancel').onclick = () => $('#srvInstDialog').close();
$('#srvInstForm').onsubmit = (e) => { e.preventDefault(); createInstServer(); };
$('#srvPackUseInst').onclick = () => { $('#srvPackDialog').close(); openInstServer(); };
$('#srvNewForm').onsubmit = (e) => { e.preventDefault(); createServer(); };
