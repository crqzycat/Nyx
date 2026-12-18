// Capes: the ones the account owns (selectable), custom capes (upload / draw) and the editor.

const CP = { owned: [], ownedError: null, ownedLoaded: false, custom: [], preview: null };

// The parts of a 64x32 cape texture that the game uses
const CAPE_RECTS = [
  { x: 1, y: 1, w: 10, h: 16, label: 'Outside (seen from behind)', color: '#8b5cf6' },
  { x: 12, y: 1, w: 10, h: 16, label: 'Inside', color: '#06b6d4' },
  { x: 0, y: 1, w: 1, h: 16 }, { x: 11, y: 1, w: 1, h: 16 }, { x: 1, y: 0, w: 10, h: 1 }, { x: 11, y: 0, w: 10, h: 1 },
];
const inCapeMask = (x, y) => CAPE_RECTS.some((r) => x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h);

const imageCache = new Map();
function loadImage(src) {
  if (!src) return Promise.resolve(null);
  if (!imageCache.has(src)) {
    imageCache.set(src, new Promise((resolve) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => resolve(null);
      img.src = src;
    }));
  }
  return imageCache.get(src);
}

// The outside of a cape (the part you see from behind), also for HD capes.
function capeFace(img) {
  const s = img.width / 64;
  return [1 * s, 1 * s, 10 * s, 16 * s];
}

function drawCapeFlat(canvas, img, k = 6) {
  canvas.width = 10 * k;
  canvas.height = 16 * k;
  const g = canvas.getContext('2d');
  if (!g || !img) return;
  g.imageSmoothingEnabled = false;
  g.drawImage(img, ...capeFace(img), 0, 0, canvas.width, canvas.height);
}

// Back view of a skin with a cape hanging over it.
// The cape hangs from the shoulders and moves a little, column by column.
function drawCapeWave(g, capeImg, k, t) {
  const [sx, sy, sw, sh] = capeFace(capeImg);
  const s = sw / 10;
  for (let i = 0; i < 10; i++) {
    const f = i / 9; // 0 next to the body, 1 at the free edge
    const lift = Math.sin(t * 2.4 - i * 0.5) * (0.2 + 0.8 * f) * 0.9;
    g.drawImage(capeImg, sx + i * s, sy, s, sh, (3 + i) * k, (8 + lift) * k, k, 16 * k);
  }
}

function drawBackView(canvas, skinImg, slim, capeImg, k = 6, t) {
  canvas.width = 16 * k;
  canvas.height = 32 * k;
  const g = canvas.getContext('2d');
  if (!g) return;
  g.imageSmoothingEnabled = false;
  if (skinImg) {
    const modern = skinImg.height >= 64;
    const aw = slim ? 3 : 4;
    const part = (sx, sy, sw, sh, dx, dy, flip) => {
      g.save();
      if (flip) { g.translate((dx + sw) * k, dy * k); g.scale(-1, 1); g.drawImage(skinImg, sx, sy, sw, sh, 0, 0, sw * k, sh * k); }
      else g.drawImage(skinImg, sx, sy, sw, sh, dx * k, dy * k, sw * k, sh * k);
      g.restore();
    };
    const leftArmX = slim ? 1 : 0;
    part(12, 20, 4, 12, 8, 20); part(modern ? 28 : 12, modern ? 52 : 20, 4, 12, 4, 20, !modern);
    part(32, 20, 8, 12, 4, 8);
    part(52, 20, aw, 12, 12, 8); part(modern ? 44 : 52, modern ? 52 : 20, aw, 12, leftArmX, 8, !modern);
    part(24, 8, 8, 8, 4, 0);
    if (modern) {
      part(12, 36, 4, 12, 8, 20); part(12, 52, 4, 12, 4, 20); part(32, 36, 8, 12, 4, 8);
      part(52, 36, aw, 12, 12, 8); part(60, 52, aw, 12, leftArmX, 8);
    }
    part(56, 8, 8, 8, 4, 0);
  }
  if (capeImg && t === undefined) g.drawImage(capeImg, ...capeFace(capeImg), 3 * k, 8 * k, 10 * k, 16 * k);
  else if (capeImg) drawCapeWave(g, capeImg, k, t);
}

function previewSkinSource() {
  const cur = SK.entries.find((e) => e.id === SK.currentId);
  if (cur) return { src: cur.image, slim: cur.variant === 'slim' };
  const d = (SK.defaults || []).find((x) => x.id === SK.currentDefault) || (SK.defaults || [])[0];
  return d ? { src: d.src, slim: d.variant === 'slim' } : null;
}

const activeOwnedCape = () => CP.owned.find((c) => c.active) || null;
const previewCapeSrc = () => (CP.preview ? CP.preview.src : (activeOwnedCape() || {}).image || null);

// ---------- loading ----------
async function loadCapes() {
  try { CP.custom = await invoke('capes_list'); } catch (e) { CP.custom = []; }
  CP.ownedError = null;
  if (SK.canApply) {
    try { CP.owned = (await invoke('capes_owned')).capes; CP.ownedLoaded = true; } catch (e) { CP.owned = []; CP.ownedError = String(e); }
  } else { CP.owned = []; CP.ownedLoaded = false; }
}

// ---------- cards ----------
function capeCard({ name, src, none = false, inUse = false, selected = false, onSelect, actions = [], menu = null }) {
  const canvas = el('canvas', { width: 60, height: 96, className: 'cape-fig' });
  if (!none) loadImage(src).then((img) => drawCapeFlat(canvas, img));
  const view = el('div', { className: 'sk-view', title: none ? 'No cape' : 'Preview', onclick: onSelect },
    none ? el('div', { className: 'cape-none', textContent: '✕' }) : canvas,
    ...(inUse ? [el('span', { className: 'sk-badge', textContent: 'In use' })] : []));
  const card = el('div', { className: 'skin-card cape-card' + (inUse ? ' in-use' : '') + (selected ? ' selected' : '') }, view,
    el('div', { className: 'sk-name', textContent: name, title: name }), el('div', { className: 'sk-actions' }, ...actions));
  if (menu) card.oncontextmenu = (e) => { e.preventDefault(); menu(e.clientX, e.clientY); };
  return card;
}

async function useCape(id) {
  await skinAction('cape', async () => {
    setStatus('Changing the cape…');
    await invoke('cape_set_active', { id });
    for (const c of CP.owned) c.active = c.id === id;
    CP.preview = null;
    setStatus('Cape changed. It can take a minute until it shows everywhere.');
  });
  renderSkins();
}

function ownedCapeSection() {
  const cards = [];
  let hint = null;
  if (!SK.canApply) hint = 'Sign in with a Microsoft account to choose between the capes you own.';
  else if (CP.ownedError) hint = CP.ownedError;
  else if (CP.ownedLoaded && !CP.owned.length) hint = 'This account does not own any capes yet.';
  else if (!CP.ownedLoaded) hint = 'Loading your capes…';
  if (SK.canApply && CP.ownedLoaded) {
    const active = activeOwnedCape();
    cards.push(capeCard({ name: 'No cape', none: true, inUse: !active && CP.owned.length > 0, onSelect: () => { CP.preview = { src: null, key: 'none' }; renderSkins(); },
      actions: active ? [el('button', { className: 'primary small', textContent: 'Use', onclick: () => useCape(null) })] : [] }));
    for (const c of CP.owned) {
      cards.push(capeCard({ name: c.alias, src: c.image, inUse: c.active, selected: CP.preview && CP.preview.src === c.image,
        onSelect: () => { CP.preview = { src: c.image }; renderSkins(); },
        menu: (x, y) => showCapeCtx(x, y, c, true),
        actions: [
          ...(c.active ? [] : [el('button', { className: 'primary small', textContent: 'Use', onclick: () => useCape(c.id) })]),
          el('button', { className: 'm-btn', textContent: 'Edit a copy', title: 'Opens a copy in the cape editor', onclick: () => openCapeEditor({ name: c.alias, src: c.image }) })],
      }));
    }
  }
  const extra = [];
  if (hint) extra.push(el('div', { className: 'note', style: 'grid-column:1/-1', textContent: hint }));
  if (CP.ownedError) extra.push(el('button', { className: 'm-btn', textContent: 'Try again', onclick: async () => { await loadCapes(); renderSkins(); } }));
  return skinSection('capes', 'Your capes', CP.owned.length, [...cards, ...extra], '');
}

async function addCapeFiles(files) {
  let added = false;
  for (const f of files) {
    if (!/\.png$/i.test(f.name)) { toast(t('{0} is not a PNG file', [f.name]), true); continue; }
    try {
      const entry = await invoke('cape_add_data', { data: b64FromBytes(new Uint8Array(await f.arrayBuffer())), name: f.name.replace(/\.png$/i, ''), replace: null });
      reportAdded(entry);
      added = true;
    } catch (e) { toast(String(e), true); }
  }
  if (added) { CP.custom = await invoke('capes_list'); S.data.skins.collapsed.customCapes = false; saveSettingsSoon(); renderSkins(); }
}

async function addCapeFromDialog() {
  let paths = null;
  try { paths = await window.__TAURI__.dialog.open({ multiple: true, filters: [{ name: 'Cape (PNG, 64×32)', extensions: ['png'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!paths) return;
  let added = false;
  for (const path of [].concat(paths)) {
    try { reportAdded(await invoke('cape_add_file', { path })); added = true; } catch (e) { toast(String(e), true); }
  }
  if (added) { CP.custom = await invoke('capes_list'); S.data.skins.collapsed.customCapes = false; saveSettingsSoon(); renderSkins(); }
}

function capeDropZone() {
  const zone = el('div', { className: 'dropzone compact', tabIndex: 0, role: 'button', onclick: addCapeFromDialog },
    el('div', { className: 'dz-icon', textContent: '⇪' }),
    el('div', { className: 't', textContent: 'Drop a cape here or click to browse' }),
    el('div', { className: 'note', textContent: 'PNG file, 64×32 pixels' }));
  zone.onkeydown = (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); addCapeFromDialog(); } };
  zone.ondragover = (e) => { e.preventDefault(); zone.classList.add('over'); };
  zone.ondragleave = () => zone.classList.remove('over');
  zone.ondrop = (e) => { e.preventDefault(); zone.classList.remove('over'); addCapeFiles([...(e.dataTransfer.files || [])]); };
  return zone;
}

async function exportCape(c) {
  let path = null;
  try { path = await window.__TAURI__.dialog.save({ defaultPath: `${c.name}.png`, filters: [{ name: 'PNG', extensions: ['png'] }] }); } catch (e) { setStatus(String(e), true); return; }
  if (!path) return;
  try { await invoke('cape_export', { id: c.id, path }); setStatus('Cape exported'); } catch (e) { setStatus(String(e), true); }
}

async function renameCape(c) {
  const name = await promptDialog('Rename cape', c.name);
  if (!name) return;
  await skinAction('cape', async () => { Object.assign(c, await invoke('cape_rename', { id: c.id, name })); });
  renderSkins();
}

async function removeCape(c) {
  if (!(await confirmDialog(t('Remove "{0}"?', [c.name]), 'The cape is removed from your library.', 'Remove', 'delete'))) return;
  await skinAction('cape', async () => { await invoke('cape_remove', { id: c.id }); CP.custom = CP.custom.filter((x) => x.id !== c.id); });
  renderSkins();
}

function customCapeSection() {
  const cards = CP.custom.map((c) => capeCard({
    name: c.name, src: c.image, selected: CP.preview && CP.preview.src === c.image,
    onSelect: () => { CP.preview = { src: c.image }; renderSkins(); },
    menu: (x, y) => showCapeCtx(x, y, c, false),
    actions: [
      el('button', { className: 'm-btn', textContent: 'Edit', onclick: () => openCapeEditor({ name: c.name, src: c.image, replaceId: c.id }) }),
      el('button', { className: 'm-btn', textContent: 'Export', title: 'Save as PNG file', onclick: () => exportCape(c) }),
      el('button', { className: 'm-btn', textContent: 'Use in Nyx', title: 'Upload as your cape for the Nyx mod', onclick: () => uploadNyxCape(c) }),
      el('button', { className: 'm-icon-btn', textContent: '✎', title: 'Rename cape', onclick: () => renameCape(c) }),
      el('button', { className: 'm-icon-btn del-cape', textContent: '✕', title: 'Remove', onclick: () => removeCape(c) })],
  }));
  const head = el('div', { className: 'cape-add' },
    el('div', { className: 'note', textContent: 'Minecraft only lets you wear capes your account owns. Custom capes are kept here to preview, edit and export as PNG for mods that load their own capes.' }),
    el('div', { className: 'cape-add-row' }, capeDropZone(), el('button', { className: 'primary', textContent: 'Create cape', onclick: () => openCapeEditor({}) }), el('button', { className: 'm-btn', textContent: 'Remove my Nyx cape', title: 'Removes your cape from the Nyx cape server', onclick: removeNyxCape })));
  const sec = skinSection('customCapes', 'Custom capes', CP.custom.length, cards, 'No custom capes yet. Create one or add a PNG file.');
  sec.querySelector('.sk-head').after(head);
  return sec;
}

// Nyx cape server: upload a custom cape so the Nyx mod shows it to everyone who runs the mod.
async function uploadNyxCape(c) {
  await skinAction('cape', async () => {
    setStatus('Uploading your cape to Nyx…');
    await invoke('cape_upload_nyx', { id: c.id });
    setStatus('Your Nyx cape is uploaded. Start the game with the Nyx mod to see it.');
  });
}

async function removeNyxCape() {
  await skinAction('cape', async () => {
    setStatus('Removing your Nyx cape…');
    await invoke('cape_remove_nyx');
    setStatus('Your Nyx cape was removed.');
  });
}

// Preview of the current skin from the front and from behind with the selected cape.
function capePreviewPanel() {
  const front = el('canvas', { className: 'sk-fig big', width: 96, height: 192 });
  const back = el('canvas', { className: 'sk-fig big', width: 96, height: 192 });
  const skin = previewSkinSource();
  const capeSrc = previewCapeSrc();
  Promise.all([loadImage(skin && skin.src), loadImage(capeSrc)]).then(([skinImg, capeImg]) => {
    if (skinImg) drawSkin(front, skinImg, skin.slim);
    drawBackView(back, skinImg, skin && skin.slim, capeImg);
  });
  const label = !CP.preview ? (activeOwnedCape() ? activeOwnedCape().alias : 'No cape') : (CP.preview.key === 'none' ? 'No cape' : 'Selected cape');
  return el('div', { className: 'cape-preview' }, front, back,
    el('div', { className: 'cp-text' }, el('div', { className: 't', textContent: 'Preview' }), el('div', { className: 'note', textContent: label }),
      el('div', { className: 'note', textContent: 'Click a cape below to see it on your skin.' })));
}

function capeSections() {
  return [ownedCapeSection(), customCapeSection()];
}

// Right-click menu for a cape card, same look and placement as the instance and server menus.
function showCapeCtx(x, y, c, owned) {
  const item = (label, fn, cls = '') => el('button', { className: cls, textContent: label, onclick: () => { hideCtx(); fn(); } });
  const preview = item(tr('Show preview'), () => { CP.preview = { src: c.image }; renderSkins(); });
  const items = owned
    ? [item(c.active ? tr('Take off') : tr('Wear'), () => useCape(c.active ? null : c.id)),
      preview,
      item(tr('Edit a copy'), () => openCapeEditor({ name: c.alias, src: c.image }))]
    : [preview,
      item(tr('Edit'), () => openCapeEditor({ name: c.name, src: c.image, replaceId: c.id })),
      item(tr('Export'), () => exportCape(c)),
      item(tr('Use in Nyx'), () => uploadNyxCape(c)),
      item(tr('Rename'), () => renameCape(c)),
      el('div', { className: 'sep' }),
      item(tr('Remove'), () => removeCape(c), 'danger-t')];
  const menu = $('#ctx');
  menu.replaceChildren(...items);
  menu.hidden = false;
  const r = menu.getBoundingClientRect();
  menu.style.left = Math.max(4, Math.min(x, innerWidth - r.width - 4)) + 'px';
  menu.style.top = Math.max(4, Math.min(y, innerHeight - r.height - 4)) + 'px';
}

// ---------- editor ----------
// The editor works on the 64x32 texture, but only the part that holds the cape net is shown.
const CE = {
  ctx: null, canvas: null, stage: null, view: null, hover: null, guide: null, coord: null,
  tool: 'pencil', size: 1, color: '#8b5cf6', alpha: 255,
  undo: [], redo: [], last: null, start: null, snap: null, drawing: false, pan: null, space: false,
  z: 20, zFit: 20, ox: 0, oy: 0, replaceId: null, dirty: false, skinImg: null, slim: false,
  mirror: false, fillShape: false, guideOn: true, gridOn: false, nyx: false,
  recent: [], anim: 0, t: 0, still: false,
};
const CE_SHAPES = ['line', 'rect', 'ellipse'];
const CE_VIEW = { w: 22, h: 20 }; // the cape net lives in x 0–21, y 0–16; labels sit just below
const CE_ZOOM = { in: 4 }; // zooming in goes up to 4x the fitted size; zooming out never goes below it
const PALETTE = ['#000000', '#3f3f3f', '#7f7f7f', '#bfbfbf', '#ffffff', '#8b5cf6', '#3b82f6', '#06b6d4', '#22c55e', '#84cc16', '#eab308', '#f97316', '#ef4444', '#ec4899', '#a855f7', '#1e3a8a', '#14532d', '#7c2d12', '#581c87', '#831843', '#fbbf24', '#fde68a', '#fca5a5', '#a7f3d0'];

const parseHex = (hex) => { const h = expandHex(hex); return [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16)); };
const rgbToHex = (r, g, b) => '#' + [r, g, b].map((v) => Math.round(v).toString(16).padStart(2, '0')).join('');
const normHex = (s) => {
  let h = String(s).trim().replace(/^#?/, '#');
  if (/^#[0-9a-f]{3}$/i.test(h)) h = '#' + [...h.slice(1)].map((c) => c + c).join('');
  return /^#[0-9a-f]{6}$/i.test(h) ? h.toLowerCase() : null;
};
const currentRgba = () => [...parseHex(CE.color), CE.alpha];
const rgbaCss = () => { const [r, g, b, a] = currentRgba(); return `rgba(${r},${g},${b},${a / 255})`; };
// Mirror pairs inside the two faces: outside 1–10 and inside 12–21.
const mirrorX = (x) => (x >= 1 && x <= 10 ? 11 - x : x >= 12 && x <= 21 ? 33 - x : null);
const regionOf = (x, y) => {
  if (!inCapeMask(x, y)) return 'Unused';
  const r = CAPE_RECTS.find((q) => q.label && x >= q.x && x < q.x + q.w && y >= q.y && y < q.y + q.h);
  return r ? r.label : 'Edge';
};

function ceSnapshot() {
  CE.undo.push(CE.ctx.getImageData(0, 0, 64, 32));
  if (CE.undo.length > 80) CE.undo.shift();
  CE.redo = [];
  CE.dirty = true;
  ceButtons();
}

function ceStep(from, to) {
  if (!from.length) return;
  to.push(CE.ctx.getImageData(0, 0, 64, 32));
  CE.ctx.putImageData(from.pop(), 0, 0);
  CE.dirty = true;
  ceButtons();
}

function ceButtons() {
  const u = $('#ceUndo'), r = $('#ceRedo');
  if (u) { u.disabled = !CE.undo.length; r.disabled = !CE.redo.length; }
}

// ---------- drawing primitives ----------
function ceWrite(x, y) {
  if (x < 0 || y < 0 || x >= 64 || y >= 32 || !inCapeMask(x, y)) return;
  if (CE.tool === 'eraser') { CE.ctx.clearRect(x, y, 1, 1); return; }
  CE.ctx.fillStyle = rgbaCss();
  CE.ctx.fillRect(x, y, 1, 1);
}

function cePlot(x, y) {
  ceWrite(x, y);
  if (CE.mirror) { const mx = mirrorX(x); if (mx !== null && mx !== x) ceWrite(mx, y); }
}

function cePaint(x, y) {
  const n = CE.size, off = Math.floor(n / 2);
  for (let dy = 0; dy < n; dy++) for (let dx = 0; dx < n; dx++) cePlot(x + dx - off, y + dy - off);
}

function ceLine(x0, y0, x1, y1) {
  const dx = Math.abs(x1 - x0), dy = -Math.abs(y1 - y0), sx = x0 < x1 ? 1 : -1, sy = y0 < y1 ? 1 : -1;
  let err = dx + dy;
  for (;;) {
    cePaint(x0, y0);
    if (x0 === x1 && y0 === y1) break;
    const e2 = 2 * err;
    if (e2 >= dy) { err += dy; x0 += sx; }
    if (e2 <= dx) { err += dx; y0 += sy; }
  }
}

function ceRect(x0, y0, x1, y1) {
  const ax = Math.min(x0, x1), bx = Math.max(x0, x1), ay = Math.min(y0, y1), by = Math.max(y0, y1);
  if (CE.fillShape) { for (let y = ay; y <= by; y++) for (let x = ax; x <= bx; x++) cePlot(x, y); return; }
  ceLine(ax, ay, bx, ay); ceLine(bx, ay, bx, by); ceLine(bx, by, ax, by); ceLine(ax, by, ax, ay);
}

function ceEllipse(x0, y0, x1, y1) {
  const ax = Math.min(x0, x1), bx = Math.max(x0, x1), ay = Math.min(y0, y1), by = Math.max(y0, y1);
  const cx = (ax + bx + 1) / 2, cy = (ay + by + 1) / 2;
  const rx = Math.max((bx - ax + 1) / 2, 0.5), ry = Math.max((by - ay + 1) / 2, 0.5);
  if (CE.fillShape) {
    for (let y = ay; y <= by; y++) for (let x = ax; x <= bx; x++) {
      const dx = (x + 0.5 - cx) / rx, dy = (y + 0.5 - cy) / ry;
      if (dx * dx + dy * dy <= 1) cePlot(x, y);
    }
    return;
  }
  const steps = Math.max(16, Math.ceil(Math.PI * (rx + ry) * 2));
  let px = null, py = null;
  for (let i = 0; i <= steps; i++) {
    const a = (i / steps) * Math.PI * 2;
    const x = Math.round(cx + rx * Math.cos(a) - 0.5), y = Math.round(cy + ry * Math.sin(a) - 0.5);
    if (px !== null && (x !== px || y !== py)) ceLine(px, py, x, y);
    px = x; py = y;
  }
}

function ceShape(tool, a, b) {
  if (tool === 'line') ceLine(a[0], a[1], b[0], b[1]);
  else if (tool === 'rect') ceRect(a[0], a[1], b[0], b[1]);
  else if (tool === 'ellipse') ceEllipse(a[0], a[1], b[0], b[1]);
}

// Replaces the connected area of one colour, but only inside the parts the game uses.
function ceFill(x, y) {
  if (!inCapeMask(x, y)) return;
  const img = CE.ctx.getImageData(0, 0, 64, 32), d = img.data;
  const at = (px, py) => (py * 64 + px) * 4;
  const start = at(x, y), target = [d[start], d[start + 1], d[start + 2], d[start + 3]];
  const fill = currentRgba();
  if (target.every((v, k) => v === fill[k])) return;
  const same = (i) => d[i] === target[0] && d[i + 1] === target[1] && d[i + 2] === target[2] && d[i + 3] === target[3];
  const stack = [[x, y]];
  while (stack.length) {
    const [px, py] = stack.pop();
    if (px < 0 || py < 0 || px >= 64 || py >= 32 || !inCapeMask(px, py)) continue;
    const i = at(px, py);
    if (!same(i)) continue;
    d[i] = fill[0]; d[i + 1] = fill[1]; d[i + 2] = fill[2]; d[i + 3] = fill[3];
    stack.push([px + 1, py], [px - 1, py], [px, py + 1], [px, py - 1]);
  }
  CE.ctx.putImageData(img, 0, 0);
  if (CE.mirror) { const mx = mirrorX(x); if (mx !== null && mx !== x) ceFill(mx, y); }
}

// Replaces every pixel of the clicked colour (on the whole cape) with the current colour.
function ceReplace(x, y) {
  if (!inCapeMask(x, y)) return;
  const img = CE.ctx.getImageData(0, 0, 64, 32), d = img.data;
  const i0 = (y * 64 + x) * 4;
  const target = [d[i0], d[i0 + 1], d[i0 + 2], d[i0 + 3]], fill = currentRgba();
  if (target.every((v, k) => v === fill[k])) return;
  for (let py = 0; py < 32; py++) for (let px = 0; px < 64; px++) {
    if (!inCapeMask(px, py)) continue;
    const i = (py * 64 + px) * 4;
    if (d[i] === target[0] && d[i + 1] === target[1] && d[i + 2] === target[2] && d[i + 3] === target[3]) {
      d[i] = fill[0]; d[i + 1] = fill[1]; d[i + 2] = fill[2]; d[i + 3] = fill[3];
    }
  }
  CE.ctx.putImageData(img, 0, 0);
}

// Mirrors the whole face left to right (both faces).
function ceFlip() {
  ceSnapshot();
  const img = CE.ctx.getImageData(0, 0, 64, 32), d = img.data, src = new Uint8ClampedArray(d);
  for (let y = 0; y <= 16; y++) for (let x = 1; x <= 21; x++) {
    const mx = mirrorX(x);
    if (mx === null) continue;
    const from = (y * 64 + x) * 4, to = (y * 64 + mx) * 4;
    d[to] = src[from]; d[to + 1] = src[from + 1]; d[to + 2] = src[from + 2]; d[to + 3] = src[from + 3];
  }
  CE.ctx.putImageData(img, 0, 0);
}

// Fills the cape with a simple pattern, built from the current colour.
function ceTemplate(kind) {
  ceSnapshot();
  const img = CE.ctx.getImageData(0, 0, 64, 32), d = img.data;
  const [r, g, b] = parseHex(CE.color);
  const lighten = (c) => Math.round(c + (255 - c) * 0.45);
  const darken = (c, w) => Math.round(c * (1 - w));
  let seed = 7;
  const rnd = () => { seed = (seed * 1664525 + 1013904223) >>> 0; return seed / 4294967296; };
  for (let y = 0; y < 32; y++) for (let x = 0; x < 64; x++) {
    if (!inCapeMask(x, y)) continue;
    let c = [r, g, b, 255];
    if (kind === 'gradient') { const w = Math.min(1, y / 16) * 0.7; c = [darken(r, w), darken(g, w), darken(b, w), 255]; }
    else if (kind === 'stripes') { if (Math.floor(y / 2) % 2) c = [lighten(r), lighten(g), lighten(b), 255]; }
    else if (kind === 'stars') {
      c = [12, 12, 24, 255];
      if (rnd() < 0.07) { const v = 170 + Math.floor(rnd() * 85); c = [v, v, v, 255]; }
    }
    const i = (y * 64 + x) * 4;
    d[i] = c[0]; d[i + 1] = c[1]; d[i + 2] = c[2]; d[i + 3] = c[3];
  }
  CE.ctx.putImageData(img, 0, 0);
}

// ---------- tool, colour and flag state ----------
function ceTool(name) {
  CE.tool = name;
  document.querySelectorAll('#ceTools button[data-tool]').forEach((b) => b.classList.toggle('active', b.dataset.tool === name));
  if (CE.canvas) CE.canvas.style.cursor = name === 'picker' ? 'copy' : (name === 'fill' || name === 'replace') ? 'cell' : 'crosshair';
}

function ceSetColor(hex) {
  CE.color = hex;
  const c = $('#ceColor'); if (c) c.value = hex;
  const h = $('#ceHex'); if (h) h.value = hex;
  if (CE.tool === 'eraser') ceTool('pencil');
}

function ceRemember(hex) {
  CE.recent = [hex, ...CE.recent.filter((c) => c !== hex)].slice(0, 12);
  const box = $('#ceRecent');
  if (box) box.replaceChildren(...CE.recent.map(swatchBtn));
}

function swatchBtn(hex) {
  const b = el('button', { className: 'ce-sw', title: hex, onclick: () => ceSetColor(hex) });
  b.style.background = hex;
  return b;
}

function ceFlag(name) {
  if (name === 'mirror') CE.mirror = !CE.mirror;
  else if (name === 'fill') CE.fillShape = !CE.fillShape;
  else if (name === 'guide') { CE.guideOn = !CE.guideOn; CE.guide.classList.toggle('hide-guide', !CE.guideOn); }
  else if (name === 'grid') { CE.gridOn = !CE.gridOn; CE.guide.classList.toggle('show-grid', CE.gridOn); }
  ceSyncFlags();
}

function ceSyncFlags() {
  const on = { mirror: CE.mirror, fill: CE.fillShape, guide: CE.guideOn, grid: CE.gridOn };
  document.querySelectorAll('#ceTools button[data-flag]').forEach((b) => b.classList.toggle('active', !!on[b.dataset.flag]));
}

// ---------- view: zoom and pan ----------
function ceApplyView() {
  if (!CE.stage) return;
  const vw = CE.view.clientWidth, vh = CE.view.clientHeight;
  // only pan inside the cape net, never into the unused part of the texture
  CE.ox = Math.min(Math.max(0, CE.ox), Math.max(0, CE_VIEW.w * CE.z - vw));
  CE.oy = Math.min(Math.max(0, CE.oy), Math.max(0, CE_VIEW.h * CE.z - vh));
  Object.assign(CE.stage.style, { width: 64 * CE.z + 'px', height: 32 * CE.z + 'px', left: -CE.ox + 'px', top: -CE.oy + 'px' });
}

// Zooms around a point of the viewport, so the pixel under the pointer stays put.
function ceZoom(factor, px, py) {
  const nz = Math.min(CE.zFit * CE_ZOOM.in, Math.max(CE.zFit, Math.round(CE.z * factor)));
  if (nz === CE.z) return;
  const ux = (px + CE.ox) / CE.z, uy = (py + CE.oy) / CE.z;
  CE.z = nz;
  CE.ox = ux * nz - px;
  CE.oy = uy * nz - py;
  ceApplyView();
}

function ceZoomCenter(factor) {
  ceZoom(factor, CE.view.clientWidth / 2, CE.view.clientHeight / 2);
}

// Fits the cape net into the viewport and shows its top left corner.
function ceFit() {
  const vw = CE.view.clientWidth || 660;
  CE.zFit = Math.max(4, Math.floor(vw / CE_VIEW.w));
  CE.z = CE.zFit;
  CE.ox = 0; CE.oy = 0;
  ceApplyView();
}

function ceHover(x, y) {
  if (!CE.hover) return;
  const off = Math.floor(CE.size / 2), z = CE.z;
  Object.assign(CE.hover.style, { display: 'block', left: (x - off) * z + 'px', top: (y - off) * z + 'px', width: CE.size * z + 'px', height: CE.size * z + 'px' });
  CE.coord.textContent = `${x}, ${y} · ${tr(regionOf(x, y))}`;
}

function cePixel(e) {
  const r = CE.canvas.getBoundingClientRect();
  return [Math.min(63, Math.max(0, Math.floor(((e.clientX - r.left) / r.width) * 64))), Math.min(31, Math.max(0, Math.floor(((e.clientY - r.top) / r.height) * 32)))];
}

// ---------- pointer ----------
function ceEnd() {
  const wasStroke = CE.drawing;
  CE.drawing = false; CE.last = null; CE.snap = null;
  if (wasStroke && CE.tool !== 'eraser') ceRemember(CE.color);
}

function cePointer(e) {
  const [x, y] = cePixel(e);
  if (e.type === 'pointermove' || e.type === 'pointerdown') ceHover(x, y);

  if (e.type === 'pointerdown') {
    if (e.button === 1 || CE.space) {
      e.preventDefault();
      CE.pan = { sx: e.clientX, sy: e.clientY, ox: CE.ox, oy: CE.oy };
      CE.canvas.setPointerCapture?.(e.pointerId);
      return;
    }
    if (e.button !== 0) return;
    if (CE.tool === 'picker') {
      const p = CE.ctx.getImageData(x, y, 1, 1).data;
      if (p[3]) { ceSetColor(rgbToHex(p[0], p[1], p[2])); CE.alpha = p[3]; syncAlpha(); }
      return;
    }
    ceSnapshot();
    CE.drawing = true; CE.start = [x, y]; CE.last = [x, y];
    CE.canvas.setPointerCapture?.(e.pointerId);
    if (CE.tool === 'fill') { ceFill(x, y); ceEnd(); }
    else if (CE.tool === 'replace') { ceReplace(x, y); ceEnd(); }
    else if (CE_SHAPES.includes(CE.tool)) CE.snap = CE.ctx.getImageData(0, 0, 64, 32);
    else cePaint(x, y);
  } else if (e.type === 'pointermove') {
    if (CE.pan) {
      CE.ox = CE.pan.ox - (e.clientX - CE.pan.sx);
      CE.oy = CE.pan.oy - (e.clientY - CE.pan.sy);
      ceApplyView();
      return;
    }
    if (!CE.drawing) return;
    if (CE.tool === 'pencil' || CE.tool === 'eraser') {
      if (CE.last) ceLine(CE.last[0], CE.last[1], x, y);
      CE.last = [x, y];
    } else if (CE.snap) {
      CE.ctx.putImageData(CE.snap, 0, 0);
      ceShape(CE.tool, CE.start, [x, y]);
    }
  } else {
    if (CE.pan) { CE.pan = null; return; }
    if (CE.drawing) ceEnd();
  }
}

function syncAlpha() {
  const a = $('#ceAlpha'); if (a) a.value = Math.round(CE.alpha / 2.55);
}

// ---------- animation: the preview cape waves ----------
function ceRender() {
  const back = $('#cePrevBack'), flat = $('#cePrevFlat');
  if (back) drawBackView(back, CE.skinImg, CE.slim, CE.canvas, 6, CE.still ? undefined : CE.t);
  if (flat) drawCapeFlat(flat, CE.canvas, 8);
}

function ceFrame(ts) {
  CE.anim = requestAnimationFrame(ceFrame);
  if (!CE.still) CE.t = ts / 1000;
  ceRender();
}

function ceStartLoop() { if (!CE.anim) CE.anim = requestAnimationFrame(ceFrame); }
function ceStopLoop() { cancelAnimationFrame(CE.anim); CE.anim = 0; }

// ---------- dialog ----------
const swatchPalette = () => el('div', { className: 'ce-palette' }, ...PALETTE.map(swatchBtn));

function ceGuideSvg() {
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 64 32');
  svg.setAttribute('class', 'ce-guide');
  const holes = CAPE_RECTS.map((r) => `M${r.x} ${r.y}h${r.w}v${r.h}h${-r.w}Z`).join(' ');
  const shade = document.createElementNS(ns, 'path');
  shade.setAttribute('d', `M0 0H64V32H0Z ${holes}`);
  shade.setAttribute('fill-rule', 'evenodd');
  shade.setAttribute('class', 'ce-shade');
  svg.append(shade);
  for (const r of CAPE_RECTS) {
    const rect = document.createElementNS(ns, 'rect');
    for (const [k, v] of Object.entries({ x: r.x, y: r.y, width: r.w, height: r.h })) rect.setAttribute(k, v);
    rect.setAttribute('class', 'ce-outline');
    if (r.color) rect.setAttribute('stroke', r.color);
    svg.append(rect);
    if (r.label) {
      const text = document.createElementNS(ns, 'text');
      text.setAttribute('x', r.x + 0.5); text.setAttribute('y', r.y + r.h + 1.8); text.setAttribute('class', 'ce-label');
      text.setAttribute('fill', r.color);
      text.textContent = tr(r.label);
      svg.append(text);
    }
  }
  const grid = document.createElementNS(ns, 'path');
  grid.setAttribute('class', 'ce-grid');
  grid.setAttribute('d', Array.from({ length: 63 }, (_, i) => `M${i + 1} 0V32`).join('') + Array.from({ length: 31 }, (_, i) => `M0 ${i + 1}H64`).join(''));
  svg.append(grid);
  return svg;
}

async function closeCapeEditor(force = false) {
  const d = $('#capeEditor');
  if (!force && CE.dirty && !(await confirmDialog('Discard your drawing?', 'The changes to this cape are not saved.', 'Discard'))) return;
  CE.dirty = false;
  if (d.open) d.close();
}

async function saveCape() {
  const face = CE.ctx.getImageData(1, 1, 10, 16).data;
  if (!face.some((v, k) => k % 4 === 3 && v > 0)) { toast(t('Draw something on the outside first'), true); return; }
  const name = $('#ceName').value.trim() || tr('My cape');
  const data = CE.canvas.toDataURL('image/png').split(',')[1];
  let entry;
  try {
    entry = await invoke('cape_add_data', { data, name, replace: CE.replaceId });
  } catch (e) { toast(String(e), true); return; }
  CP.custom = await invoke('capes_list');
  CP.preview = { src: (CP.custom.find((c) => c.id === entry.id) || {}).image || null };
  S.data.skins.collapsed.customCapes = false;
  saveSettingsSoon();
  CE.dirty = false;
  $('#capeEditor').close();
  toast(t('Cape "{0}" saved', [entry.name]));
  if (CE.nyx) {
    try {
      setStatus(t('Uploading your cape to Nyx…'));
      await invoke('cape_upload_nyx', { id: entry.id });
      setStatus(t('Your Nyx cape is uploaded. Start the game with the Nyx mod to see it.'));
    } catch (e) { toast(String(e), true); }
  }
  renderSkins();
}

async function openCapeEditor({ name = '', src = null, replaceId = null }) {
  const d = $('#capeEditor');
  Object.assign(CE, {
    undo: [], redo: [], dirty: false, replaceId, tool: 'pencil', last: null, start: null, snap: null,
    drawing: false, pan: null, space: false, size: 1, mirror: false, fillShape: false,
    guideOn: true, gridOn: false, nyx: false, ox: 0, oy: 0, zFit: 20, z: 20,
  });
  const canvas = el('canvas', { id: 'ceCanvas', width: 64, height: 32 });
  CE.canvas = canvas;
  CE.ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!CE.ctx) { setStatus('This view cannot draw.', true); return; }
  CE.ctx.imageSmoothingEnabled = false;
  CE.hover = el('div', { className: 'ce-hover' });
  CE.guide = ceGuideSvg();
  CE.stage = el('div', { className: 'ce-stage' }, canvas, CE.guide, CE.hover);
  CE.view = el('div', { className: 'ce-view', id: 'ceView' }, CE.stage);
  CE.coord = el('span', { className: 'ce-coord' });
  for (const ev of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) canvas.addEventListener(ev, cePointer);
  canvas.addEventListener('pointerleave', () => { CE.hover.style.display = 'none'; CE.coord.textContent = ''; });
  CE.view.addEventListener('wheel', (e) => {
    e.preventDefault();
    const r = CE.view.getBoundingClientRect();
    ceZoom(e.deltaY < 0 ? 1.25 : 0.8, e.clientX - r.left, e.clientY - r.top);
  }, { passive: false });

  const toolBtn = (tool, label, key) => {
    const b = el('button', { textContent: tr(label), title: `${tr(label)} (${key.toUpperCase()})`, onclick: () => ceTool(tool) });
    b.dataset.tool = tool; b.dataset.key = key;
    return b;
  };
  const flagBtn = (flag, label, key) => {
    const b = el('button', { textContent: tr(label), title: key ? `${tr(label)} (${key.toUpperCase()})` : tr(label), onclick: () => ceFlag(flag) });
    b.dataset.flag = flag;
    if (key) b.dataset.key = key;
    return b;
  };
  const actBtn = (label, key, fn) => {
    const b = el('button', { textContent: tr(label), title: key ? `${tr(label)} (${key.toUpperCase()})` : tr(label), onclick: fn });
    if (key) b.dataset.key = key;
    return b;
  };
  const group = (title, ...kids) => el('div', { className: 'ce-group' }, el('div', { className: 'gt', textContent: tr(title) }), ...kids);
  const grid = (...kids) => el('div', { className: 'ce-grid-btns' }, ...kids);

  const sizeSel = el('select', { id: 'ceSize', title: tr('Brush size'), onchange: (e) => { CE.size = +e.target.value; } },
    ...[1, 2, 3, 4].map((n) => el('option', { value: n, textContent: `${n} px` })));
  const colorIn = el('input', { type: 'color', id: 'ceColor', value: CE.color, oninput: (e) => ceSetColor(e.target.value) });
  const hexIn = el('input', { type: 'text', id: 'ceHex', maxLength: 7, value: CE.color, spellcheck: false,
    onchange: (e) => { const v = normHex(e.target.value); if (v) ceSetColor(v); else e.target.value = CE.color; } });
  const alphaIn = el('input', { type: 'range', id: 'ceAlpha', min: 0, max: 100, value: 100,
    oninput: (e) => { CE.alpha = Math.round(+e.target.value * 2.55); } });
  const zoomBtns = el('div', { className: 'ce-zoom' },
    el('button', { textContent: '−', title: `${tr('Zoom out')} (-)`, onclick: () => ceZoomCenter(0.8) }),
    el('button', { textContent: '+', title: `${tr('Zoom in')} (+)`, onclick: () => ceZoomCenter(1.25) }),
    el('button', { textContent: tr('Fit'), onclick: ceFit }),
    CE.coord);

  const tools = el('div', { className: 'ce-col', id: 'ceTools' },
    group('Tools',
      grid(toolBtn('pencil', 'Pencil', 'b'), toolBtn('eraser', 'Eraser', 'e'), toolBtn('fill', 'Fill', 'g'), toolBtn('replace', 'Replace', 'c'),
        toolBtn('picker', 'Pick color', 'i'), toolBtn('line', 'Line', 'l'), toolBtn('rect', 'Rectangle', 'r'), toolBtn('ellipse', 'Ellipse', 'o')),
      el('label', {}, tr('Brush'), sizeSel),
      grid(flagBtn('mirror', 'Mirror', 'm'), flagBtn('fill', 'Filled shape', 'f'))),
    group('Color',
      el('div', { className: 'ce-colorrow' }, colorIn, hexIn),
      el('label', {}, tr('Opacity'), alphaIn),
      swatchPalette(),
      el('div', { className: 'ce-palette', id: 'ceRecent' })),
    group('Templates',
      grid(actBtn('Gradient', '', () => ceTemplate('gradient')), actBtn('Stripes', '', () => ceTemplate('stripes')),
        actBtn('Stars', '', () => ceTemplate('stars')), actBtn('Flip', 'x', ceFlip)),
      actBtn('Clear', '', () => { ceSnapshot(); CE.ctx.clearRect(0, 0, 64, 32); })),
    group('History',
      grid(el('button', { id: 'ceUndo', textContent: tr('Undo'), title: 'Ctrl+Z', onclick: () => ceStep(CE.undo, CE.redo) }),
        el('button', { id: 'ceRedo', textContent: tr('Redo'), title: 'Ctrl+Y', onclick: () => ceStep(CE.redo, CE.undo) }))),
    group('View',
      grid(flagBtn('guide', 'Show guide', ''), flagBtn('grid', 'Pixel grid', ''))));

  const skin = previewSkinSource();
  $('#ceBody').replaceChildren(
    el('div', { className: 'ce-head' },
      el('h3', { textContent: replaceId ? tr('Edit cape') : tr('Cape editor') }),
      el('label', {}, tr('Name'), el('input', { id: 'ceName', maxLength: 32, value: name || tr('My cape') }))),
    el('div', { className: 'ce-main' },
      tools,
      el('div', { className: 'ce-center' }, CE.view, zoomBtns),
      el('div', { className: 'ce-side' },
        el('div', { className: 't', textContent: tr('Preview') }),
        el('canvas', { id: 'cePrevBack', className: 'sk-fig big' }),
        el('canvas', { id: 'cePrevFlat' }),
        el('div', { className: 'note', textContent: tr('Only the colored areas are used by the game.') }))),
    el('div', { className: 'note', textContent: tr('Space + drag or middle mouse to pan, scroll to zoom.') }),
    el('div', { className: 'ce-foot' },
      el('label', { className: 'check' },
        el('input', { type: 'checkbox', onchange: (e) => { CE.nyx = e.target.checked; } }),
        el('span', { textContent: tr('Use in Nyx after saving') })),
      el('div', { className: 'row' },
        el('button', { textContent: tr('Cancel'), onclick: () => closeCapeEditor() }),
        el('button', { className: 'primary', textContent: tr('Save cape'), onclick: saveCape }))));

  ceTool('pencil');
  ceSyncFlags();
  ceButtons();
  ceRemember(CE.color);

  // starting point: an existing cape (scaled to 64x32 with hard pixels), otherwise empty
  if (src) {
    const img = await loadImage(src);
    if (img) {
      CE.ctx.drawImage(img, 0, 0, 64, 32);
      if (img.width !== 64) toast(t('Scaled to 64×32 for the editor'));
    }
  }
  CE.skinImg = skin ? await loadImage(skin.src) : null;
  CE.slim = !!(skin && skin.slim);
  CE.still = !!(window.matchMedia && matchMedia('(prefers-reduced-motion: reduce)').matches);

  d.onkeydown = (e) => {
    if (e.target.tagName === 'INPUT' && !['checkbox', 'color', 'range'].includes(e.target.type)) return;
    const k = e.key.toLowerCase(), mod = e.ctrlKey || e.metaKey;
    if (mod && k === 'z') { e.preventDefault(); ceStep(e.shiftKey ? CE.redo : CE.undo, e.shiftKey ? CE.undo : CE.redo); }
    else if (mod && k === 'y') { e.preventDefault(); ceStep(CE.redo, CE.undo); }
    else if (e.key === ' ') { e.preventDefault(); CE.space = true; }
    else if (k === '+' || k === '=') { e.preventDefault(); ceZoomCenter(1.25); }
    else if (k === '-') { e.preventDefault(); ceZoomCenter(0.8); }
    else if (!mod && !e.altKey) {
      const b = d.querySelector(`#ceTools button[data-key="${k}"]`);
      if (b) { e.preventDefault(); b.click(); }
    }
  };
  d.onkeyup = (e) => { if (e.key === ' ') CE.space = false; };
  d.onclose = () => ceStopLoop();
  d.oncancel = (e) => { e.preventDefault(); closeCapeEditor(); };
  if (!d.open) d.showModal();
  ceFit();
  ceStartLoop();
}
