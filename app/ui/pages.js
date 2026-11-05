// Statistics, skins and screenshots.

const fmtDur = (secs) => fmtPlaytime(secs) || '0m';
const SVGNS = 'http://www.w3.org/2000/svg';
function svgEl(tag, attrs = {}, text) {
  const n = document.createElementNS(SVGNS, tag);
  for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
  if (text !== undefined) n.textContent = text;
  return n;
}

// ---------- statistics ----------
const ST = { sessions: [], list: [] };

// Monday 00:00 (local time) of the week that contains the time stamp
function weekStart(ts) {
  const d = new Date(ts * 1000);
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  return d.getTime();
}

async function loadStats() {
  try { ST.sessions = await invoke('get_sessions'); } catch (e) { ST.sessions = []; }
  try { ST.list = await invoke('list_instances'); } catch (e) { ST.list = []; }
  for (const i of ST.list) names[i.id] = i.name;
  const sel = $('#stInst');
  const keep = sel.value;
  sel.replaceChildren(el('option', { value: '', textContent: 'All instances' }), ...ST.list.map((i) => el('option', { value: i.id, textContent: i.name })));
  sel.value = ST.list.some((i) => i.id === keep) ? keep : '';
  renderStats();
}
$('#stInst').onchange = renderStats;
$('#stRange').onchange = renderStats;

function weeklyBuckets(sessions, weeks) {
  const now = Math.floor(Date.now() / 1000);
  const first = new Date(weekStart(now));
  const buckets = [];
  for (let k = weeks - 1; k >= 0; k--) {
    const d = new Date(first);
    d.setDate(d.getDate() - 7 * k);
    buckets.push({ start: d.getTime(), secs: 0, n: 0 });
  }
  for (const s of sessions) {
    const b = buckets.find((x) => weekStart(s.start) === x.start);
    if (b) { b.secs += s.secs; b.n++; }
  }
  return buckets;
}

function renderStats() {
  const id = $('#stInst').value;
  const weeks = +$('#stRange').value || 12;
  const sessions = ST.sessions.filter((s) => !id || s.id === id);
  const insts = ST.list.filter((i) => !id || i.id === id);
  const buckets = weeklyBuckets(sessions, weeks);
  const now = Date.now() / 1000;
  const total = insts.reduce((a, i) => a + (i.played_secs || 0), 0);
  const last7 = sessions.filter((s) => s.start >= now - 7 * 86400).reduce((a, s) => a + s.secs, 0);
  const inRange = buckets.reduce((a, b) => a + b.secs, 0);
  const count = buckets.reduce((a, b) => a + b.n, 0);
  const card = (v, k) => el('div', { className: 'stat-card' }, el('div', { className: 'v', textContent: v }), el('div', { className: 'k', textContent: k }));
  $('#stCards').replaceChildren(
    card(fmtDur(total), 'Total playtime'), card(fmtDur(last7), 'Last 7 days'),
    card(fmtDur(Math.round(inRange / weeks)), 'Average per week'), card(String(count), 'Sessions in this range'));

  // bar chart
  const W = 600, H = 200, padL = 34, padB = 24, padT = 16;
  const max = Math.max(3600, ...buckets.map((b) => b.secs));
  const hoursMax = Math.ceil(max / 3600);
  const svgNode = $('#stChart');
  svgNode.replaceChildren();
  for (let g = 0; g <= 4; g++) {
    const y = padT + (H - padT - padB) * (1 - g / 4);
    svgNode.append(svgEl('line', { x1: padL, x2: W, y1: y, y2: y, stroke: 'var(--line)', 'stroke-width': 1 }));
    svgNode.append(svgEl('text', { x: padL - 6, y: y + 4, 'text-anchor': 'end' }, `${Math.round((hoursMax * g) / 4 * 10) / 10}h`));
  }
  const slot = (W - padL) / buckets.length;
  buckets.forEach((b, k) => {
    const h = ((H - padT - padB) * b.secs) / (hoursMax * 3600);
    const x = padL + k * slot + slot * 0.15;
    const bar = svgEl('rect', { class: 'bar', x, y: H - padB - h, width: slot * 0.7, height: Math.max(h, b.secs ? 2 : 0), rx: 3 });
    bar.append(svgEl('title', {}, `${new Date(b.start).toLocaleDateString(locale())}: ${fmtDur(b.secs)}`));
    svgNode.append(bar);
    if (weeks <= 12 || k % 2 === 0) svgNode.append(svgEl('text', { x: x + slot * 0.35, y: H - 8, 'text-anchor': 'middle' }, new Date(b.start).toLocaleDateString(locale(), { day: 'numeric', month: 'numeric' })));
  });
  $('#stNote').textContent = tr('Weekly statistics are recorded from the first game you play with this version on. The total playtime includes earlier sessions.');

  // per instance
  const sorted = [...insts].sort((a, b) => (b.played_secs || 0) - (a.played_secs || 0));
  const top = Math.max(1, ...sorted.map((i) => i.played_secs || 0));
  const rows = $('#stRows');
  rows.replaceChildren();
  if (!sorted.length) rows.append(el('div', { className: 'm-empty', textContent: 'No instances yet.' }));
  for (const i of sorted) {
    const bar = el('div', { className: 'st-bar' }, el('i'));
    bar.firstChild.style.width = ((i.played_secs || 0) / top) * 100 + '%';
    rows.append(el('div', { className: 'st-row' },
      el('div', { className: 't', textContent: i.name }),
      el('div', { textContent: fmtDur(i.played_secs) }),
      bar,
      el('div', { className: 'd last', textContent: i.last_played ? new Date(i.last_played * 1000).toLocaleDateString(locale()) : '–' })));
  }
}

// ---------- skins ----------
// Front view of a skin on a canvas (64x64 or the old 64x32 format).
function drawSkin(canvas, img) {
  const k = 10;
  canvas.width = 16 * k;
  canvas.height = 32 * k;
  const g = canvas.getContext('2d');
  g.imageSmoothingEnabled = false;
  const modern = img.height >= 64;
  const part = (sx, sy, sw, sh, dx, dy, flip) => {
    g.save();
    if (flip) { g.translate((dx + sw) * k, dy * k); g.scale(-1, 1); g.drawImage(img, sx, sy, sw, sh, 0, 0, sw * k, sh * k); }
    else g.drawImage(img, sx, sy, sw, sh, dx * k, dy * k, sw * k, sh * k);
    g.restore();
  };
  part(4, 20, 4, 12, 4, 20); part(modern ? 20 : 4, modern ? 52 : 20, 4, 12, 8, 20, !modern);
  part(20, 20, 8, 12, 4, 8);
  part(44, 20, 4, 12, 0, 8); part(modern ? 36 : 44, modern ? 52 : 20, 4, 12, 12, 8, !modern);
  part(8, 8, 8, 8, 4, 0);
  if (modern) {
    part(4, 36, 4, 12, 4, 20); part(4, 52, 4, 12, 8, 20); part(20, 36, 8, 12, 4, 8);
    part(44, 36, 4, 12, 0, 8); part(52, 52, 4, 12, 12, 8);
  }
  part(40, 8, 8, 8, 4, 0);
}

async function loadSkins() {
  const box = $('#set-skins');
  const acc = accountList.find((a) => a.active);
  box.replaceChildren();
  const panel = el('div', { className: 'panel' }, el('h3', { textContent: 'Skin' }));
  box.append(panel);
  if (!acc) { panel.append(el('div', { className: 'note', textContent: 'Add an account first (Account tab).' })); return; }
  if (acc.kind !== 'microsoft') { panel.append(el('div', { className: 'note', textContent: 'Offline accounts have no skin. Sign in with a Microsoft account to see and change your skin.' })); return; }
  const canvas = el('canvas', { width: 160, height: 320 });
  canvas.style.width = '120px';
  canvas.style.height = '240px';
  const variant = el('select', { id: 'skinVariant' }, el('option', { value: 'classic', textContent: 'Classic (wide arms)' }), el('option', { value: 'slim', textContent: 'Slim (thin arms)' }));
  const pick = el('button', { className: 'primary', textContent: 'Change skin…', onclick: async () => {
    let path = null;
    try { path = await window.__TAURI__.dialog.open({ multiple: false, filters: [{ name: 'Skin (PNG, 64×64)', extensions: ['png'] }] }); } catch (e) { setStatus(String(e), true); return; }
    if (!path) return;
    pick.disabled = true;
    setStatus('Uploading the skin…');
    try {
      await invoke('change_skin', { path, variant: variant.value });
      setStatus('Skin changed. It can take a minute until it shows everywhere.');
      delete heads[acc.uuid];
      await showAccount();
      await showSkin(acc, canvas, status);
    } catch (e) { setStatus(String(e), true); }
    pick.disabled = false;
  } });
  const status = el('div', { className: 'note' });
  panel.append(el('div', { className: 'skin-box' }, canvas,
    el('div', { style: 'display:flex;flex-direction:column;gap:12px;min-width:240px' },
      el('div', { className: 't', textContent: acc.name }), el('label', {}, 'Model', variant), pick,
      el('div', { className: 'note', textContent: 'The skin must be a PNG file with 64×64 pixels.' }), status)));
  showSkin(acc, canvas, status);
}

async function showSkin(acc, canvas, status) {
  let url = null;
  try { url = await invoke('get_skin', { uuid: acc.uuid }); } catch (e) { /* default skin */ }
  if (!url) { status.textContent = tr('This account uses a default skin.'); canvas.getContext('2d').clearRect(0, 0, canvas.width, canvas.height); return; }
  status.textContent = '';
  const img = new Image();
  img.onload = () => drawSkin(canvas, img);
  img.src = url;
}

// ---------- screenshots ----------
const SH = { id: null, files: [], idx: 0, thumbs: new Map(), queue: [], active: 0, observer: null };

function makeThumb(dataUrl) {
  return new Promise((resolve) => {
    const img = new Image();
    img.onload = () => {
      const w = 360, h = Math.max(1, Math.round((img.height / img.width) * w));
      const c = document.createElement('canvas');
      c.width = w; c.height = h;
      c.getContext('2d').drawImage(img, 0, 0, w, h);
      resolve(c.toDataURL('image/jpeg', 0.78));
    };
    img.onerror = () => resolve(null);
    img.src = dataUrl;
  });
}

function pumpThumbs() {
  while (SH.active < 3 && SH.queue.length) {
    const job = SH.queue.shift();
    SH.active++;
    invoke('read_screenshot', { id: job.id, name: job.name })
      .then(makeThumb)
      .then((thumb) => { if (thumb) { SH.thumbs.set(job.key, thumb); job.done(thumb); } })
      .catch(() => {})
      .finally(() => { SH.active--; pumpThumbs(); });
  }
}

function wantThumb(id, name, done) {
  const key = id + '/' + name;
  if (SH.thumbs.has(key)) return done(SH.thumbs.get(key));
  SH.queue.push({ id, name, key, done });
  pumpThumbs();
}

async function loadScreenshots() {
  if (!M.inst) return;
  const id = M.inst.id;
  SH.id = id;
  let list = [];
  try { list = await invoke('list_files', { id, rel: 'screenshots' }); } catch (e) { list = []; }
  if (!M.inst || M.inst.id !== id) return;
  SH.files = list.filter((f) => !f.is_dir && /\.(png|jpe?g)$/i.test(f.name)).sort((a, b) => (b.modified || 0) - (a.modified || 0));
  SH.queue = [];
  const box = $('#shots');
  box.replaceChildren();
  if (!SH.files.length) { box.append(el('div', { className: 'm-empty', style: 'grid-column:1/-1', textContent: 'No screenshots yet. Press F2 in the game.' })); return; }
  SH.observer?.disconnect();
  SH.observer = typeof IntersectionObserver === 'function'
    ? new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        SH.observer.unobserve(e.target);
        const name = e.target.dataset.name;
        wantThumb(id, name, (thumb) => { e.target.prepend(el('img', { src: thumb, alt: name })); });
      }
    }, { root: null, rootMargin: '200px' })
    : null;
  SH.files.forEach((f, idx) => {
    const tile = el('div', { className: 'shot', onclick: () => openViewer(idx) }, el('div', { className: 'nm', textContent: f.name }));
    tile.dataset.name = f.name;
    box.append(tile);
    if (SH.observer) SH.observer.observe(tile); else wantThumb(id, f.name, (thumb) => tile.prepend(el('img', { src: thumb, alt: f.name })));
  });
}
$('#shOpen').onclick = () => invoke('open_path', { id: M.inst.id, rel: 'screenshots' }).catch((e) => setStatus(String(e), true));
$('#shReload').onclick = loadScreenshots;

async function openViewer(idx) {
  if (idx < 0 || idx >= SH.files.length) return;
  SH.idx = idx;
  const f = SH.files[idx];
  $('#vName').textContent = `${f.name}  (${idx + 1}/${SH.files.length})`;
  $('#viewer').hidden = false;
  const token = (SH.token = (SH.token || 0) + 1);
  try {
    const url = await invoke('read_screenshot', { id: SH.id, name: f.name });
    if (token === SH.token) $('#vImg').src = url;
  } catch (e) { setStatus(String(e), true); }
}
const closeViewer = () => { $('#viewer').hidden = true; $('#vImg').removeAttribute('src'); };
$('#vClose').onclick = closeViewer;
$('#vPrev').onclick = () => openViewer(SH.idx - 1);
$('#vNext').onclick = () => openViewer(SH.idx + 1);
$('#viewer').onclick = (e) => { if (e.target === $('#viewer')) closeViewer(); };
$('#vFolder').onclick = () => invoke('open_path', { id: SH.id, rel: 'screenshots/' + SH.files[SH.idx].name }).catch((e) => setStatus(String(e), true));
$('#vDelete').onclick = async () => {
  const f = SH.files[SH.idx];
  if (!(await confirmDialog(t('Delete "{0}"?', [f.name]), 'The file will be deleted.', 'Delete', 'delete'))) return;
  try { await invoke('delete_file', { id: SH.id, rel: 'screenshots/' + f.name }); } catch (e) { setStatus(String(e), true); return; }
  closeViewer();
  loadScreenshots();
};
document.addEventListener('keydown', (e) => {
  if ($('#viewer').hidden) return;
  if (e.key === 'Escape') closeViewer();
  if (e.key === 'ArrowLeft') openViewer(SH.idx - 1);
  if (e.key === 'ArrowRight') openViewer(SH.idx + 1);
});
