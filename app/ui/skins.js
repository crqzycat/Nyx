// Skins page: "Your skins" (everything you added) and "Default skins", both collapsible.

const DEFAULT_SKINS = [
  ['steve', 'Steve', 'classic'], ['alex', 'Alex', 'slim'], ['ari', 'Ari', 'classic'], ['efe', 'Efe', 'slim'], ['kai', 'Kai', 'classic'],
  ['makena', 'Makena', 'slim'], ['noor', 'Noor', 'slim'], ['sunny', 'Sunny', 'classic'], ['zuri', 'Zuri', 'classic'],
];
const SK = { entries: [], currentId: null, currentDefault: null, defaults: null, busy: false, canApply: false, acc: null };

// FNV-1a, the same hash the backend uses for skin ids
function fnv64Hex(bytes) {
  let h = 0xcbf29ce484222325n;
  for (const b of bytes) h = ((h ^ BigInt(b)) * 0x100000001b3n) & 0xffffffffffffffffn;
  return h.toString(16).padStart(16, '0');
}
const bytesFromDataUrl = (url) => Uint8Array.from(atob(url.split(',')[1] || ''), (c) => c.charCodeAt(0));
function b64FromBytes(bytes) {
  let s = '';
  for (let i = 0; i < bytes.length; i += 0x8000) s += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(s);
}

// Front view of a skin on a canvas, with the second layer. Slim skins have 3 pixel arms.
function drawSkin(canvas, img, slim = false, k = 6) {
  canvas.width = 16 * k;
  canvas.height = 32 * k;
  const g = canvas.getContext('2d');
  if (!g) return;
  g.imageSmoothingEnabled = false;
  const modern = img.height >= 64;
  const aw = slim ? 3 : 4;
  const part = (sx, sy, sw, sh, dx, dy, flip) => {
    g.save();
    if (flip) { g.translate((dx + sw) * k, dy * k); g.scale(-1, 1); g.drawImage(img, sx, sy, sw, sh, 0, 0, sw * k, sh * k); }
    else g.drawImage(img, sx, sy, sw, sh, dx * k, dy * k, sw * k, sh * k);
    g.restore();
  };
  const rightArmX = slim ? 1 : 0;
  part(4, 20, 4, 12, 4, 20); part(modern ? 20 : 4, modern ? 52 : 20, 4, 12, 8, 20, !modern);
  part(20, 20, 8, 12, 4, 8);
  part(44, 20, aw, 12, rightArmX, 8); part(modern ? 36 : 44, modern ? 52 : 20, aw, 12, 12, 8, !modern);
  part(8, 8, 8, 8, 4, 0);
  if (modern) {
    part(4, 36, 4, 12, 4, 20); part(4, 52, 4, 12, 8, 20); part(20, 36, 8, 12, 4, 8);
    part(44, 36, aw, 12, rightArmX, 8); part(52, 52, aw, 12, 12, 8);
  }
  part(40, 8, 8, 8, 4, 0);
}

async function loadDefaultSkins() {
  if (SK.defaults) return;
  SK.defaults = [];
  for (const [id, name, variant] of DEFAULT_SKINS) {
    const src = `skins/default/${id}.png`;
    let bytes = null;
    try { bytes = new Uint8Array(await (await fetch(src)).arrayBuffer()); } catch (e) { /* shown without apply support */ }
    SK.defaults.push({ id, name, variant, src, hash: bytes ? fnv64Hex(bytes) : null, data: bytes ? b64FromBytes(bytes) : null });
  }
}

function sortedSkins() {
  const used = S.data.skins.sort === 'used';
  const key = (e) => (used ? e.lastUsed || 0 : e.added || 0);
  return [...SK.entries].sort((a, b) => key(b) - key(a) || (b.added || 0) - (a.added || 0));
}

function skinCard({ name, src, slim, inUse, apply, extra = [] }) {
  const canvas = el('canvas', { width: 96, height: 192, className: 'sk-fig' });
  const img = new Image();
  img.onload = () => drawSkin(canvas, img, slim);
  img.src = src;
  const can = SK.canApply && !!apply;
  const card = el('div', { className: 'skin-card' + (inUse ? ' in-use' : '') },
      el('div', { className: 'sk-view', title: inUse ? 'In use' : (SK.canApply ? 'Use this skin' : 'Sign in with a Microsoft account to use skins'), onclick: () => { if (can && !inUse) apply(); } }, canvas,
          ...(inUse ? [el('span', { className: 'sk-badge', textContent: 'In use' })] : [])),
      el('div', { className: 'sk-name', textContent: name, title: name }),
      el('div', { className: 'sk-meta' }, el('span', { textContent: slim ? 'Slim' : 'Classic' })),
      el('div', { className: 'sk-actions' },
          ...(inUse ? [] : [el('button', { className: 'primary small', textContent: 'Use', disabled: !can, onclick: apply })]), ...extra));
  return card;
}

async function skinAction(label, fn) {
  if (SK.busy) return;
  SK.busy = true;
  try { await fn(); } catch (e) { setStatus(String(e), true); }
  SK.busy = false;
}

async function applyEntry(e) {
  await skinAction('apply', async () => {
    setStatus('Uploading the skin…');
    await invoke('skin_apply', { id: e.id });
    SK.currentId = e.id; SK.currentDefault = null;
    e.lastUsed = Math.floor(Date.now() / 1000);
    setStatus('Skin changed. It can take a minute until it shows everywhere.');
    afterSkinChange();
  });
  renderSkins();
}

async function applyDefault(d) {
  if (!d.data) { setStatus('This skin file could not be read.', true); return; }
  await skinAction('apply', async () => {
    setStatus('Uploading the skin…');
    await invoke('skin_apply_data', { data: d.data, variant: d.variant });
    SK.currentDefault = d.id; SK.currentId = null;
    setStatus('Skin changed. It can take a minute until it shows everywhere.');
    afterSkinChange();
  });
  renderSkins();
}

function afterSkinChange() {
  renderHeroSkin();
  if (SK.acc) delete heads[SK.acc.uuid];
  SKIN_PREVIEW.cache = {};
  showAccount();
}

async function renameEntry(e) {
  const name = await promptDialog('Rename skin', e.name);
  if (!name) return;
  await skinAction('rename', async () => { const u = await invoke('skin_update', { id: e.id, name, variant: null }); Object.assign(e, u); });
  renderSkins();
}

async function setEntryModel(e, variant) {
  await skinAction('model', async () => { const u = await invoke('skin_update', { id: e.id, name: null, variant }); Object.assign(e, u); });
  renderSkins();
}

async function deleteEntry(e) {
  if (!(await confirmDialog(t('Remove "{0}"?', [e.name]), 'The skin is removed from your list. Your account keeps its current skin.', 'Remove', 'delete'))) return;
  await skinAction('remove', async () => { await invoke('skin_remove', { id: e.id }); SK.entries = SK.entries.filter((x) => x.id !== e.id); });
  renderSkins();
}

// ---------- adding skins ----------
function reportAdded(entry) {
  toast(entry.existed ? t('"{0}" is already in your skins', [entry.name]) : t('Added "{0}"', [entry.name]));
}

async function reloadEntries() {
  SK.entries = await invoke('skins_list');
}

async function addFromFiles(files) {
  let added = false;
  for (const f of files) {
    if (!/\.png$/i.test(f.name)) { toast(t('{0} is not a PNG file', [f.name]), true); continue; }
    try {
      const entry = await invoke('skin_add_data', { data: b64FromBytes(new Uint8Array(await f.arrayBuffer())), name: f.name.replace(/\.png$/i, '') });
      reportAdded(entry);
      added = true;
    } catch (e) { toast(String(e), true); }
  }
  if (added) { S.data.skins.collapsed.your = false; saveSettingsSoon(); await reloadEntries(); renderSkins(); }
}

async function addFromDialog() {
  let paths = null;
  try { paths = await window.__TAURI__.dialog.open({ multiple: true, filters: [{ name: 'Skin (PNG, 64×64)', extensions: ['png'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!paths) return;
  let added = false;
  for (const path of [].concat(paths)) {
    try { reportAdded(await invoke('skin_add_file', { path })); added = true; } catch (e) { toast(String(e), true); }
  }
  if (added) { S.data.skins.collapsed.your = false; saveSettingsSoon(); await reloadEntries(); renderSkins(); }
}

async function stealSkin() {
  const name = await promptDialog('Steal skin: enter a player name', '');
  if (!name) return;
  await skinAction('steal', async () => {
    setStatus(t('Looking up {0}…', [name]));
    const entry = await invoke('skin_steal', { name });
    reportAdded(entry);
    setStatus('Skin saved to your skins');
    S.data.skins.collapsed.your = false;
    saveSettingsSoon();
    await reloadEntries();
  });
  renderSkins();
}

// Files dropped next to the drop field must not make the window navigate to them.
for (const type of ['dragover', 'drop']) {
  document.addEventListener(type, (e) => { if (e.dataTransfer && [...(e.dataTransfer.types || [])].includes('Files')) e.preventDefault(); });
}

function dropZone() {
  const zone = el('div', { className: 'dropzone', tabIndex: 0, role: 'button', onclick: addFromDialog },
      el('div', { className: 'dz-icon', textContent: '⇪' }),
      el('div', { className: 't', textContent: 'Drop a skin here or click to browse' }),
      el('div', { className: 'note', textContent: 'PNG file, 64×64 pixels' }));
  zone.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); addFromDialog(); } };
  zone.ondragover = (e) => { e.preventDefault(); zone.classList.add('over'); };
  zone.ondragleave = () => zone.classList.remove('over');
  zone.ondrop = (e) => { e.preventDefault(); zone.classList.remove('over'); addFromFiles([...(e.dataTransfer.files || [])]); };
  return zone;
}

// ---------- page ----------
function skinSection(key, title, count, cards, emptyText) {
  const collapsed = !!S.data.skins.collapsed[key];
  const wrap = el('div', { className: 'sk-section' + (collapsed ? ' collapsed' : '') });
  const head = el('button', { className: 'sk-head', onclick: () => {
      S.data.skins.collapsed[key] = !S.data.skins.collapsed[key];
      wrap.classList.toggle('collapsed', S.data.skins.collapsed[key]);
      head.setAttribute('aria-expanded', String(!S.data.skins.collapsed[key]));
      saveSettingsSoon();
    } }, el('span', { className: 'chev', textContent: '▾' }), el('span', { className: 'sk-title', textContent: title }), el('span', { className: 'count', textContent: `(${count})` }));
  head.setAttribute('aria-expanded', String(!collapsed));
  wrap.append(head, el('div', { className: 'skin-grid' }, ...(cards.length ? cards : [el('div', { className: 'lib-empty', textContent: emptyText })])));
  return wrap;
}

function renderSkins() {
  const box = $('#skinsBox');
  if (!box) return;
  box.replaceChildren();
  const sort = el('select', { title: 'Sort by', onchange: (e) => { S.data.skins.sort = e.target.value; saveSettingsSoon(); renderSkins(); } },
      el('option', { value: 'added', textContent: 'Date added' }), el('option', { value: 'used', textContent: 'Last used' }));
  sort.value = S.data.skins.sort;
  const bar = el('div', { className: 'lib-toolbar' }, el('label', { className: 'lib-size' }, el('span', { textContent: 'Sort by' }), sort),
      el('span', { style: 'flex:1' }), el('button', { className: 'm-btn', textContent: 'Steal skin', onclick: stealSkin }));
  const mine = sortedSkins().map((e) => {
    const model = el('select', { className: 'sk-model', title: 'Model', onchange: (ev) => setEntryModel(e, ev.target.value) },
        el('option', { value: 'classic', textContent: 'Classic' }), el('option', { value: 'slim', textContent: 'Slim' }));
    model.value = e.variant;
    return skinCard({
      name: e.name, src: e.image, slim: e.variant === 'slim', inUse: e.id === SK.currentId, apply: () => applyEntry(e),
      extra: [model,
        el('button', { className: 'm-icon-btn', textContent: '✎', title: 'Rename skin', onclick: () => renameEntry(e) }),
        el('button', { className: 'm-icon-btn del', textContent: '✕', title: 'Remove', onclick: () => deleteEntry(e) })],
    });
  });
  const defaults = (SK.defaults || []).map((d) => skinCard({ name: d.name, src: d.src, slim: d.variant === 'slim', inUse: d.id === SK.currentDefault, apply: () => applyDefault(d) }));
  const notice = !SK.acc ? 'Add an account first (Account tab).'
      : SK.acc.kind !== 'microsoft' ? 'Offline accounts have no skin. Sign in with a Microsoft account to use skins. You can still collect skins here.' : null;
  box.append(
      ...(notice ? [el('div', { className: 'note', style: 'margin-bottom:14px', textContent: notice })] : []),
      capePreviewPanel(), bar, dropZone(),
      skinSection('your', 'Your skins', mine.length, mine, 'No skins yet. Add one above or steal one from a player.'),
      skinSection('defaults', 'Default skins', defaults.length, defaults, 'The default skins could not be loaded.'),
      ...capeSections());
}

async function loadSkins() {
  const acc = accountList.find((a) => a.active) || null;
  SK.acc = acc;
  SK.canApply = !!acc && acc.kind === 'microsoft';
  SK.currentId = null; SK.currentDefault = null;
  await loadDefaultSkins();
  try { await reloadEntries(); } catch (e) { SK.entries = []; setStatus(String(e), true); }
  renderSkins();
  loadCapes().then(() => { if (currentTab === 'skins') renderSkins(); });
  if (!SK.canApply) return;
  // which skin is on the account right now? Unknown ones are added to "Your skins".
  let url = null;
  try { url = await invoke('get_skin', { uuid: acc.uuid }); } catch (e) { /* default skin */ }
  if (url) SKIN_PREVIEW.cache[acc.uuid] = url;
  if (!url) return;
  const hash = fnv64Hex(bytesFromDataUrl(url));
  const def = SK.defaults.find((d) => d.hash === hash);
  if (def) SK.currentDefault = def.id;
  else {
    if (!SK.entries.some((e) => e.id === hash)) {
      try { await invoke('skin_register_current', { dataUrl: url }); await reloadEntries(); } catch (e) { /* keep going */ }
    }
    if (SK.entries.some((e) => e.id === hash)) SK.currentId = hash;
  }
  if (currentTab === 'skins') renderSkins();
}

// ---------- skin preview: the current skin in the sidebar, on every page ----------
// Only one get_skin request per account is ever in flight, failures are not cached,
// and the preview never falls back to Steve unless the active account is known to be offline.
const SKIN_PREVIEW = { cache: {}, inflight: {}, shownKey: null, ready: false, retry: null };
let skinPreviewSeq = 0;

const skinPreviewOn = () => !!(S.data.skins && S.data.skins.preview && S.data.skins.preview.enabled);

function loadSkinImage(src) {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = src;
  });
}

// Slim skins leave the outer column of the right arm (x 47, y 20-31) empty on 64x64 skins.
function isSlimSkin(img) {
  if (img.height < 64) return false;
  const c = document.createElement('canvas');
  c.width = 64;
  c.height = 64;
  const g = c.getContext('2d', { willReadFrequently: true });
  if (!g) return false;
  g.drawImage(img, 0, 0);
  const px = g.getImageData(47, 20, 1, 12).data;
  for (let i = 3; i < px.length; i += 4) if (px[i] > 0) return false;
  return true;
}

// One shared request per account; a successful result is cached, a failure is not.
function skinPreviewFetch(acc) {
  if (SKIN_PREVIEW.cache[acc.uuid]) return Promise.resolve(SKIN_PREVIEW.cache[acc.uuid]);
  if (!SKIN_PREVIEW.inflight[acc.uuid]) {
    SKIN_PREVIEW.inflight[acc.uuid] = invoke('get_skin', { uuid: acc.uuid })
        .then((url) => { if (url) SKIN_PREVIEW.cache[acc.uuid] = url; return url || null; })
        .catch(() => null)
        .finally(() => { delete SKIN_PREVIEW.inflight[acc.uuid]; });
  }
  return SKIN_PREVIEW.inflight[acc.uuid];
}

async function refreshSkinPreview() {
  const box = document.getElementById('skinPreview');
  const canvas = document.getElementById('skinPreviewCanvas');
  if (!box || !canvas) return;
  if (!skinPreviewOn()) { box.hidden = true; SKIN_PREVIEW.shownKey = null; return; }
  if (!SKIN_PREVIEW.ready) return; // accounts not loaded yet, nothing to show
  const seq = ++skinPreviewSeq;
  const acc = accountList.find((a) => a.active) || null;
  const microsoft = !!acc && acc.kind === 'microsoft';
  let src = null;
  if (!microsoft) src = 'skins/default/steve.png'; // offline or no account: Minecraft shows Steve
  else src = await skinPreviewFetch(acc);
  if (seq !== skinPreviewSeq) return; // a newer refresh has started
  if (!src) {
    // could not load the skin: keep what is shown, try again later
    if (!SKIN_PREVIEW.shownKey) box.hidden = true;
    if (!SKIN_PREVIEW.retry) SKIN_PREVIEW.retry = setTimeout(() => { SKIN_PREVIEW.retry = null; refreshSkinPreview(); }, 20000);
    return;
  }
  const key = (microsoft ? 'ms:' + acc.uuid : 'steve') + ':' + src.length;
  if (key === SKIN_PREVIEW.shownKey && !box.hidden) { box.title = acc ? acc.name : tr('Skin'); return; }
  const img = await loadSkinImage(src);
  if (seq !== skinPreviewSeq) return;
  if (!img) return;
  drawSkin(canvas, img, isSlimSkin(img), 3);
  SKIN_PREVIEW.shownKey = key;
  box.title = acc ? acc.name : tr('Skin');
  box.hidden = false;
  box.onclick = () => { if (currentTab !== 'skins') showTab('skins'); };
}

function applySkinPreview() { refreshSkinPreview(); }