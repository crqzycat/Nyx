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
{
  let pending = null;
  const redraw = () => { if (currentTab !== 'stats') return; clearTimeout(pending); pending = setTimeout(renderStats, 60); };
  window.addEventListener('resize', redraw);
  if (typeof ResizeObserver === 'function') new ResizeObserver(redraw).observe($('#stChart').parentNode);
}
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
  // Drawn at the real width, so text is never stretched; redrawn when the window size changes.
  const svgNode = $('#stChart');
  const W = Math.max(320, Math.round(svgNode.getBoundingClientRect().width || 600)), H = 200, padL = 40, padB = 24, padT = 16;
  svgNode.setAttribute('viewBox', `0 0 ${W} ${H}`);
  const max = Math.max(3600, ...buckets.map((b) => b.secs));
  const hoursMax = Math.ceil(max / 3600);
  svgNode.replaceChildren();
  for (let g = 0; g <= 4; g++) {
    const y = padT + (H - padT - padB) * (1 - g / 4);
    svgNode.append(svgEl('line', { x1: padL, x2: W, y1: y, y2: y, stroke: 'var(--line)', 'stroke-width': 1 }));
    svgNode.append(svgEl('text', { x: padL - 6, y: y + 4, 'text-anchor': 'end' }, `${Math.round((hoursMax * g) / 4 * 10) / 10}h`));
  }
  const slot = (W - padL) / buckets.length;
  const labelEvery = Math.max(1, Math.ceil(52 / slot));
  buckets.forEach((b, k) => {
    const h = ((H - padT - padB) * b.secs) / (hoursMax * 3600);
    const x = padL + k * slot + slot * 0.15;
    const bar = svgEl('rect', { class: 'bar', x, y: H - padB - h, width: slot * 0.7, height: Math.max(h, b.secs ? 2 : 0), rx: 3 });
    bar.append(svgEl('title', {}, `${new Date(b.start).toLocaleDateString(locale())}: ${fmtDur(b.secs)}`));
    svgNode.append(bar);
    if ((buckets.length - 1 - k) % labelEvery === 0) svgNode.append(svgEl('text', { x: x + slot * 0.35, y: H - 8, 'text-anchor': 'middle' }, new Date(b.start).toLocaleDateString(locale(), { day: 'numeric', month: 'numeric' })));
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

// ---------- playtime per world and per server ----------
// Each server or world is one row with its total. Below it, the same playtime per instance.
function renderGroupRows() {
  const box = $('#stGroupRows');
  if (!box) return;
  const byWorld = $('#stGroup').value === 'world';
  const id = $('#stInst').value;
  const sessions = ST.sessions.filter((s) => !id || s.id === id);
  const keyOf = (s) => (byWorld
    ? (s.world || t('Unknown world'))
    : (s.server || (s.world ? t('Single player') : t('Unknown'))));
  const groups = new Map();
  for (const s of sessions) {
    const k = keyOf(s);
    if (!groups.has(k)) groups.set(k, { total: 0, n: 0, perInst: new Map() });
    const g = groups.get(k);
    g.total += s.secs;
    g.n++;
    const p = g.perInst.get(s.id) || { secs: 0, n: 0 };
    p.secs += s.secs;
    p.n++;
    g.perInst.set(s.id, p);
  }
  box.replaceChildren();
  const rows = [...groups.entries()].sort((a, b) => b[1].total - a[1].total);
  if (!rows.length) { box.append(el('p', { className: 'note', textContent: t('No sessions yet.') })); return; }
  for (const [k, g] of rows) {
    box.append(el('div', { className: 'item' },
      el('div', { className: 'grow' },
        el('div', { className: 't', textContent: k }),
        el('div', { className: 'd', textContent: t('{0} sessions', [g.n]) })),
      el('div', { className: 't', textContent: fmtDur(g.total) })));
    for (const [iid, p] of [...g.perInst.entries()].sort((a, b) => b[1].secs - a[1].secs)) {
      box.append(el('div', { className: 'item', style: 'margin-left:28px' },
        el('div', { className: 'grow' },
          el('div', { className: 'd', textContent: '↳ ' + instName(iid) }),
          el('div', { className: 'd', textContent: t('{0} sessions', [p.n]) })),
        el('div', { className: 'd', textContent: fmtDur(p.secs) })));
    }
  }
}

// Wrap the existing redraw so both blocks update together, and re-bind the controls to the new function.
const renderStatsBase = renderStats;
renderStats = function () { renderStatsBase(); renderGroupRows(); };
$('#stInst').onchange = renderStats;
$('#stRange').onchange = renderStats;
$('#stGroup').onchange = renderGroupRows;
