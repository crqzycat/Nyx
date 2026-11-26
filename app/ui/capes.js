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
function drawBackView(canvas, skinImg, slim, capeImg, k = 6) {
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
  if (capeImg) g.drawImage(capeImg, ...capeFace(capeImg), 3 * k, 8 * k, 10 * k, 16 * k);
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
function capeCard({ name, src, none = false, inUse = false, selected = false, onSelect, actions = [] }) {
  const canvas = el('canvas', { width: 60, height: 96, className: 'cape-fig' });
  if (!none) loadImage(src).then((img) => drawCapeFlat(canvas, img));
  const view = el('div', { className: 'sk-view', title: none ? 'No cape' : 'Preview', onclick: onSelect },
    none ? el('div', { className: 'cape-none', textContent: '✕' }) : canvas,
    ...(inUse ? [el('span', { className: 'sk-badge', textContent: 'In use' })] : []));
  return el('div', { className: 'skin-card cape-card' + (inUse ? ' in-use' : '') + (selected ? ' selected' : '') }, view,
    el('div', { className: 'sk-name', textContent: name, title: name }), el('div', { className: 'sk-actions' }, ...actions));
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
    actions: [
      el('button', { className: 'm-btn', textContent: 'Edit', onclick: () => openCapeEditor({ name: c.name, src: c.image, replaceId: c.id }) }),
      el('button', { className: 'm-btn', textContent: 'Export', title: 'Save as PNG file', onclick: () => exportCape(c) }),
      el('button', { className: 'm-btn', textContent: 'Use in Nyx', title: 'Upload as your cape for the Nyx mod', onclick: () => uploadNyxCape(c) }),
      el('button', { className: 'm-icon-btn', textContent: '✎', title: 'Rename cape', onclick: () => renameCape(c) }),
      el('button', { className: 'm-icon-btn del', textContent: '✕', title: 'Remove', onclick: () => removeCape(c) })],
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

// ---------- editor ----------
const CE = { ctx: null, canvas: null, tool: 'pencil', size: 1, color: '#8b5cf6', undo: [], redo: [], last: null, drawing: false, replaceId: null, dirty: false, skinImg: null, slim: false, raf: 0, recent: [] };
const PALETTE = ['#000000', '#3f3f3f', '#7f7f7f', '#bfbfbf', '#ffffff', '#8b5cf6', '#3b82f6', '#06b6d4', '#22c55e', '#84cc16', '#eab308', '#f97316', '#ef4444', '#ec4899', '#a855f7', '#1e3a8a', '#14532d', '#7c2d12', '#581c87', '#831843', '#fbbf24', '#fde68a', '#fca5a5', '#a7f3d0'];

const hexToRgba = (hex) => { const h = expandHex(hex); return [parseInt(h.slice(1, 3), 16), parseInt(h.slice(3, 5), 16), parseInt(h.slice(5, 7), 16), 255]; };
const rgbaToHex = (r, g, b) => '#' + [r, g, b].map((v) => v.toString(16).padStart(2, '0')).join('');

function ceSnapshot() {
  CE.undo.push(CE.ctx.getImageData(0, 0, 64, 32));
  if (CE.undo.length > 60) CE.undo.shift();
  CE.redo = [];
  CE.dirty = true;
  ceButtons();
}

function ceStep(from, to) {
  if (!from.length) return;
  to.push(CE.ctx.getImageData(0, 0, 64, 32));
  CE.ctx.putImageData(from.pop(), 0, 0);
  CE.dirty = true;
  ceButtons(); cePreviewSoon();
}

function ceButtons() {
  const u = $('#ceUndo'), r = $('#ceRedo');
  if (u) { u.disabled = !CE.undo.length; r.disabled = !CE.redo.length; }
}

function cePreviewSoon() {
  if (CE.raf) return;
  CE.raf = requestAnimationFrame(() => {
    CE.raf = 0;
    const back = $('#cePrevBack'), flat = $('#cePrevFlat');
    if (!back) return;
    drawBackView(back, CE.skinImg, CE.slim, CE.canvas);
    drawCapeFlat(flat, CE.canvas, 8);
  });
}

function cePaint(x, y) {
  const n = CE.size, off = Math.floor(n / 2);
  for (let dy = 0; dy < n; dy++) {
    for (let dx = 0; dx < n; dx++) {
      const px = x + dx - off, py = y + dy - off;
      if (px < 0 || py < 0 || px >= 64 || py >= 32 || !inCapeMask(px, py)) continue;
      if (CE.tool === 'eraser') CE.ctx.clearRect(px, py, 1, 1);
      else { CE.ctx.fillStyle = CE.color; CE.ctx.fillRect(px, py, 1, 1); }
    }
  }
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

// Replaces the connected area of one colour, but only inside the parts the game uses.
function ceFill(x, y) {
  if (!inCapeMask(x, y)) return;
  const img = CE.ctx.getImageData(0, 0, 64, 32), d = img.data;
  const at = (px, py) => (py * 64 + px) * 4;
  const start = at(x, y), target = [d[start], d[start + 1], d[start + 2], d[start + 3]];
  const fill = CE.tool === 'eraser' ? [0, 0, 0, 0] : hexToRgba(CE.color);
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
}

function cePixel(e) {
  const r = CE.canvas.getBoundingClientRect();
  return [Math.min(63, Math.max(0, Math.floor(((e.clientX - r.left) / r.width) * 64))), Math.min(31, Math.max(0, Math.floor(((e.clientY - r.top) / r.height) * 32)))];
}

function ceSetColor(hex) {
  CE.color = hex;
  const input = $('#ceColor');
  if (input) input.value = hex;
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

function ceTool(name) {
  CE.tool = name;
  document.querySelectorAll('#ceTools button[data-tool]').forEach((b) => b.classList.toggle('active', b.dataset.tool === name));
}

function cePointer(e) {
  const [x, y] = cePixel(e);
  if (e.type === 'pointerdown') {
    if (e.button !== 0) return;
    if (CE.tool === 'picker') {
      const p = CE.ctx.getImageData(x, y, 1, 1).data;
      if (p[3]) ceSetColor(rgbaToHex(p[0], p[1], p[2]));
      return;
    }
    ceSnapshot();
    CE.drawing = true;
    CE.canvas.setPointerCapture?.(e.pointerId);
    if (CE.tool === 'fill') { ceFill(x, y); CE.drawing = false; ceRemember(CE.color); }
    else { CE.last = [x, y]; cePaint(x, y); }
    cePreviewSoon();
  } else if (e.type === 'pointermove' && CE.drawing && CE.last) {
    ceLine(CE.last[0], CE.last[1], x, y);
    CE.last = [x, y];
    cePreviewSoon();
  } else if (CE.drawing) {
    CE.drawing = false; CE.last = null;
    if (CE.tool === 'pencil') ceRemember(CE.color);
  }
}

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
  try {
    const entry = await invoke('cape_add_data', { data, name, replace: CE.replaceId });
    CP.custom = await invoke('capes_list');
    CP.preview = { src: (CP.custom.find((c) => c.id === entry.id) || {}).image || null };
    S.data.skins.collapsed.customCapes = false;
    saveSettingsSoon();
    toast(t('Cape "{0}" saved', [entry.name]));
    CE.dirty = false;
    $('#capeEditor').close();
    renderSkins();
  } catch (e) { toast(String(e), true); }
}

async function openCapeEditor({ name = '', src = null, replaceId = null }) {
  const d = $('#capeEditor');
  Object.assign(CE, { undo: [], redo: [], dirty: false, replaceId, tool: 'pencil', last: null, drawing: false, size: 1 });
  const canvas = el('canvas', { id: 'ceCanvas', width: 64, height: 32 });
  CE.canvas = canvas;
  CE.ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!CE.ctx) { setStatus('This view cannot draw.', true); return; }
  for (const ev of ['pointerdown', 'pointermove', 'pointerup', 'pointercancel']) canvas.addEventListener(ev, cePointer);
  const guide = ceGuideSvg();
  const board = el('div', { className: 'ce-board' }, canvas, guide);

  const toolBtn = (tool, label, key) => { const b = el('button', { textContent: label, title: `${tr(label)} (${key})`, onclick: () => ceTool(tool) }); b.dataset.tool = tool; b.dataset.key = key.toLowerCase(); return b; };
  const sizeSel = el('select', { id: 'ceSize', title: 'Brush size', onchange: (e) => { CE.size = +e.target.value; } },
    ...[1, 2, 3, 4].map((n) => el('option', { value: n, textContent: `${n} px` })));
  const color = el('input', { type: 'color', id: 'ceColor', value: CE.color, oninput: (e) => { CE.color = e.target.value; if (CE.tool === 'eraser') ceTool('pencil'); } });
  const toggle = (label, on, fn) => el('label', { className: 'check' }, el('input', { type: 'checkbox', checked: on, onchange: (e) => fn(e.target.checked) }), el('span', { textContent: label }));
  const tools = el('div', { className: 'ce-tools', id: 'ceTools' },
    toolBtn('pencil', 'Pencil', 'B'), toolBtn('eraser', 'Eraser', 'E'), toolBtn('fill', 'Fill', 'G'), toolBtn('picker', 'Pick color', 'I'),
    el('label', {}, 'Brush', sizeSel), el('label', {}, 'Color', color),
    el('div', { className: 'ce-palette' }, ...PALETTE.map(swatchBtn)),
    el('div', { className: 'ce-palette', id: 'ceRecent' }),
    el('div', { className: 'o-icon-btns' },
      el('button', { id: 'ceUndo', textContent: 'Undo', title: 'Ctrl+Z', onclick: () => ceStep(CE.undo, CE.redo) }),
      el('button', { id: 'ceRedo', textContent: 'Redo', title: 'Ctrl+Y', onclick: () => ceStep(CE.redo, CE.undo) })),
    el('button', { textContent: 'Clear', onclick: () => { ceSnapshot(); CE.ctx.clearRect(0, 0, 64, 32); cePreviewSoon(); } }),
    toggle('Show guide', true, (on) => { guide.classList.toggle('hide-guide', !on); }),
    toggle('Pixel grid', false, (on) => { guide.classList.toggle('show-grid', on); }));
  const side = el('div', { className: 'ce-side' },
    el('div', { className: 't', textContent: 'Preview' }), el('canvas', { id: 'cePrevBack', className: 'sk-fig big' }),
    el('div', { className: 'note', textContent: 'Outside' }), el('canvas', { id: 'cePrevFlat' }),
    el('div', { className: 'note', textContent: 'Only the colored areas are used by the game.' }));
  $('#ceBody').replaceChildren(
    el('h3', { textContent: replaceId ? 'Edit cape' : 'Cape editor' }),
    el('label', {}, 'Name', el('input', { id: 'ceName', maxLength: 32, value: name || tr('My cape') })),
    el('div', { className: 'ce-main' }, tools, board, side),
    el('div', { className: 'row' }, el('button', { textContent: 'Cancel', onclick: () => closeCapeEditor() }), el('button', { className: 'primary', textContent: 'Save cape', onclick: saveCape })));
  ceTool('pencil');
  ceButtons();
  ceRemember(CE.color);

  // starting point: an existing cape (scaled to 64x32), otherwise empty
  if (src) {
    const img = await loadImage(src);
    if (img) CE.ctx.drawImage(img, 0, 0, 64, 32);
  }
  const skin = previewSkinSource();
  CE.skinImg = skin ? await loadImage(skin.src) : null;
  CE.slim = !!(skin && skin.slim);
  cePreviewSoon();
  d.onkeydown = (e) => {
    if (e.target.tagName === 'INPUT' && e.target.type !== 'checkbox' && e.target.type !== 'color') return;
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') { e.preventDefault(); ceStep(e.shiftKey ? CE.redo : CE.undo, e.shiftKey ? CE.undo : CE.redo); }
    else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'y') { e.preventDefault(); ceStep(CE.redo, CE.undo); }
    else if (!e.ctrlKey && !e.metaKey && !e.altKey) { const b = document.querySelector(`#ceTools button[data-key="${e.key.toLowerCase()}"]`); if (b) ceTool(b.dataset.tool); }
  };
  d.oncancel = (e) => { e.preventDefault(); closeCapeEditor(); };
  if (!d.open) d.showModal();
}
