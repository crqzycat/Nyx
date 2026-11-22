// Sidebar, library, context menu, home layout and instance page tabs.

// ---------- small shared helpers ----------
function toast(text, isError = false, ms = 3500, action = null) {
  const n = el('div', { className: 'toast' + (isError ? ' err' : ''), textContent: text });
  if (action) {
    // e.g. "Undo": the toast stays longer so there is time to click it
    n.append(' ', el('button', { className: 'toast-act', textContent: action.label, onclick: () => { n.remove(); action.run(); } }));
    ms = Math.max(ms, 10000);
  }
  $('#toasts').append(n);
  setTimeout(() => n.remove(), ms);
}

function promptDialog(title, value = '') {
  return new Promise((resolve) => {
    const d = $('#promptDialog');
    const input = $('#promptInput');
    $('#promptTitle').textContent = tr(title);
    input.value = value;
    input.onkeydown = (e) => { if (e.key === 'Enter') { e.preventDefault(); d.returnValue = 'ok'; d.close(); } };
    d.returnValue = 'cancel';
    d.onclose = () => resolve(d.returnValue === 'ok' ? input.value.trim() : null);
    d.showModal();
    input.focus();
    input.select();
  });
}

// A question with several answers. `options` = [[value, label, className?], ...]; resolves to the value, or null if cancelled.
function choiceDialog(title, text, options) {
  return new Promise((resolve) => {
    const d = $('#choiceDialog');
    $('#choiceTitle').textContent = tr(title);
    $('#choiceText').textContent = tr(text);
    d.returnValue = '';
    $('#choiceButtons').replaceChildren(
      el('button', { textContent: 'Cancel', onclick: () => d.close('') }),
      ...options.map(([value, label, cls]) => el('button', { className: cls || '', textContent: label, onclick: () => d.close(value) })));
    d.onclose = () => resolve(d.returnValue || null);
    d.showModal();
  });
}

// Keeps known ids in their saved order and appends new ones (visible, unless listed in `off`).
function normalizeList(list, ids, off = []) {
  const out = [];
  for (const e of Array.isArray(list) ? list : []) if (ids.includes(e.id) && !out.some((o) => o.id === e.id)) out.push({ id: e.id, visible: e.visible !== false });
  // entries added in a newer version go behind their predecessor in the default order
  ids.forEach((id, k) => {
    if (out.some((o) => o.id === id)) return;
    let at = 0;
    for (let j = k - 1; j >= 0; j--) {
      const p = out.findIndex((o) => o.id === ids[j]);
      if (p >= 0) { at = p + 1; break; }
    }
    out.splice(at, 0, { id, visible: !off.includes(id) });
  });
  return out;
}

// ---------- sidebar ----------
const NAV = {
  home: { label: 'Home', icon: 'M3 11l9-8 9 8v10h-6v-6H9v6H3z' },
  instances: { label: 'Library', icon: 'M4.5 3h5a1.5 1.5 0 011.5 1.5v5A1.5 1.5 0 019.5 11h-5A1.5 1.5 0 013 9.5v-5A1.5 1.5 0 014.5 3zM14.5 3h5A1.5 1.5 0 0121 4.5v5a1.5 1.5 0 01-1.5 1.5h-5A1.5 1.5 0 0113 9.5v-5A1.5 1.5 0 0114.5 3zM4.5 13h5a1.5 1.5 0 011.5 1.5v5A1.5 1.5 0 019.5 21h-5A1.5 1.5 0 013 19.5v-5A1.5 1.5 0 014.5 13zM14.5 13h5a1.5 1.5 0 011.5 1.5v5a1.5 1.5 0 01-1.5 1.5h-5a1.5 1.5 0 01-1.5-1.5v-5a1.5 1.5 0 011.5-1.5z' },
  discover: { label: 'Discover', icon: 'M12 3a9 9 0 100 18 9 9 0 000-18zM15.5 8.5l-2 5-5 2 2-5z' },
  skins: { label: 'Skins', icon: 'M12 12a4 4 0 100-8 4 4 0 000 8zM4 21a8 8 0 0116 0' },
  stats: { label: 'Statistics', icon: 'M5 20V10M12 20V4M19 20v-7' },
  servers: { label: 'Servers', icon: 'M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01M12 7h4M12 17h4' },
  settings: { label: 'Settings', icon: 'M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12M20 18h0M16 4a2 2 0 100 4 2 2 0 000-4zM10 10a2 2 0 100 4 2 2 0 000-4zM18 16a2 2 0 100 4 2 2 0 000-4z' },
};
const NAV_IDS = Object.keys(NAV);

function navItems() {
  const items = normalizeList(S.data.sidebar.items, NAV_IDS);
  // Settings must stay reachable, otherwise the user could lock themselves out
  const st = items.find((i) => i.id === 'settings');
  if (st) st.visible = true;
  return items;
}

function buildNav() {
  const sb = S.data.sidebar;
  $('#nav').classList.toggle('labels', !sb.iconsOnly);
  $('#navItems').replaceChildren(...navItems().filter((i) => i.visible).map((i) => {
    const b = el('button', { className: 'nav-btn', title: NAV[i.id].label, onclick: () => showTab(i.id) }, svg(NAV[i.id].icon),
      ...(sb.iconsOnly ? [] : [el('span', { textContent: NAV[i.id].label })]));
    b.dataset.tab = i.id;
    return b;
  }));
  buildPins();
  markNav();
}

function buildPins() {
  const box = $('#navPins');
  box.replaceChildren();
  for (const id of S.data.sidebar.pinnedInstances) {
    if (!names[id]) continue;
    const b = el('button', { className: 'nav-btn pin', title: names[id], textContent: icons[id] ? '' : (names[id][0] || '?').toUpperCase(), onclick: () => openDetail(id) });
    b.style.cssText = coverCss(id);
    b.dataset.pin = id;
    box.append(b);
  }
  markNav();
}

function markNav() {
  const tab = ['detail', 'mdetail'].includes(currentTab) ? 'instances' : currentTab;
  document.querySelectorAll('#navItems .nav-btn').forEach((b) => b.classList.toggle('active', b.dataset.tab === tab));
  document.querySelectorAll('#navPins .nav-btn').forEach((b) => b.classList.toggle('running', games[b.dataset.pin] === 'running'));
}
{
  const original = updateButtons;
  updateButtons = function () { original(); markNav(); };
}

// ---------- library ----------
const LIB = { list: [], created: {}, search: '', dragId: null };

function pruneMeta(list) {
  const ids = new Set(list.map((i) => i.id));
  let changed = false;
  for (const id of Object.keys(S.data.instances)) if (!ids.has(id)) { delete S.data.instances[id]; changed = true; }
  const keepOrder = S.data.library.order.filter((id) => ids.has(id));
  if (keepOrder.length !== S.data.library.order.length) { S.data.library.order = keepOrder; changed = true; }
  const keepPins = S.data.sidebar.pinnedInstances.filter((id) => ids.has(id));
  if (keepPins.length !== S.data.sidebar.pinnedInstances.length) { S.data.sidebar.pinnedInstances = keepPins; changed = true; }
  const now = Math.floor(Date.now() / 1000);
  for (const i of list) {
    const m = instMeta(i.id);
    if (!m.added) { m.added = now; changed = true; }
  }
  if (changed) saveSettingsSoon();
}

const createdOf = (i) => LIB.created[i.id] || peekMeta(i.id).added || 0;

async function onInstancesLoaded(list) {
  LIB.list = list;
  try { LIB.created = await invoke('instance_created_times'); } catch (e) { LIB.created = {}; }
  pruneMeta(list);
  renderLibrary();
  buildPins();
}

function sortedInstances(list) {
  const L = S.data.library;
  const idx = (i) => { const n = L.order.indexOf(i.id); return n < 0 ? 1e9 : n; };
  const cmp = {
    name: (a, b) => a.name.localeCompare(b.name, locale(), { sensitivity: 'base' }),
    lastPlayed: (a, b) => (b.last_played || 0) - (a.last_played || 0),
    playtime: (a, b) => (b.played_secs || 0) - (a.played_secs || 0),
    created: (a, b) => createdOf(b) - createdOf(a),
    manual: (a, b) => idx(a) - idx(b),
  }[L.sortBy] || (() => 0);
  const out = [...list].sort(cmp);
  if (!L.favoritesFirst) return out;
  return [...out.filter((i) => peekMeta(i.id).favorite), ...out.filter((i) => !peekMeta(i.id).favorite)];
}

function allTags() {
  return [...new Set(LIB.list.flatMap((i) => peekMeta(i.id).tags || []))].sort((a, b) => a.localeCompare(b));
}

function buildLibToolbar() {
  const L = () => S.data.library;
  const seg = el('div', { className: 'seg' }, ...[['cards', 'Cards'], ['list', 'List'], ['compact', 'Compact']].map(([v, label]) => {
    const b = el('button', { textContent: label, onclick: () => { setCfg('library.view', v); renderLibrary(); } });
    b.dataset.v = v;
    return b;
  }));
  const size = el('label', { className: 'lib-size', id: 'libSizeWrap' }, el('span', { textContent: 'Size' }),
    el('input', { type: 'range', id: 'libSize', min: 150, max: 340, step: 10, oninput: (e) => { setCfg('library.cardSize', +e.target.value); $('#grid').style.setProperty('--card-min', e.target.value + 'px'); } }));
  const sort = el('select', { id: 'libSort', title: 'Sort by', onchange: (e) => { setCfg('library.sortBy', e.target.value); renderLibrary(); } },
    ...[['lastPlayed', 'Last played'], ['name', 'Name'], ['playtime', 'Playtime'], ['created', 'Created'], ['manual', 'Manual order']].map(([v, l]) => el('option', { value: v, textContent: l })));
  const fav = el('label', { className: 'check' }, el('input', { type: 'checkbox', id: 'libFav', onchange: (e) => { setCfg('library.favoritesFirst', e.target.checked); renderLibrary(); } }), el('span', { textContent: 'Favorites first' }));
  const tag = el('select', { id: 'libTag', title: 'Filter by tag', onchange: (e) => { setCfg('library.tagFilter', e.target.value); renderLibrary(); } });
  const search = el('input', { type: 'search', className: 'lib-search', id: 'libSearch', placeholder: 'Filter…', oninput: (e) => { LIB.search = e.target.value.trim().toLowerCase(); renderLibraryItems(); } });
  const group = el('button', { className: 'm-btn', textContent: '+ Group', onclick: newGroup });
  $('#libToolbar').replaceChildren(seg, size, sort, fav, tag, search, group);
  void L;
}

function syncLibToolbar() {
  const L = S.data.library;
  document.querySelectorAll('#libToolbar .seg button').forEach((b) => b.classList.toggle('active', b.dataset.v === L.view));
  $('#libSizeWrap').style.display = L.view === 'cards' ? 'flex' : 'none';
  $('#libSize').value = L.cardSize;
  $('#libSort').value = L.sortBy;
  $('#libFav').checked = !!L.favoritesFirst;
  const tags = allTags();
  if (L.tagFilter && !tags.includes(L.tagFilter)) L.tagFilter = '';
  $('#libTag').replaceChildren(el('option', { value: '', textContent: 'All tags' }), ...tags.map((x) => el('option', { value: x, textContent: x })));
  $('#libTag').value = L.tagFilter;
  $('#libTag').style.display = tags.length ? '' : 'none';
}

// The toolbar is optional (settings > Interface > Library). While it is hidden, its filters are off too.
const toolbarShown = () => !!S.data.library.showToolbar;

function renderLibrary() {
  if (!$('#libToolbar').children.length) buildLibToolbar();
  $('#libToolbar').style.display = toolbarShown() ? '' : 'none';
  if (!toolbarShown()) LIB.search = '';
  syncLibToolbar();
  renderLibraryItems();
  updateButtons();
}

function visibleInstances() {
  const L = S.data.library;
  return sortedInstances(LIB.list).filter((i) => {
    const m = peekMeta(i.id);
    if (toolbarShown() && L.tagFilter && !(m.tags || []).includes(L.tagFilter)) return false;
    if (!LIB.search) return true;
    return [i.name, i.mc_version, loaderLabel(i), ...(m.tags || [])].join(' ').toLowerCase().includes(LIB.search);
  });
}

function renderLibraryItems() {
  const L = S.data.library;
  const grid = $('#grid');
  grid.style.setProperty('--card-min', L.cardSize + 'px');
  grid.replaceChildren();
  const shown = visibleInstances();
  const groups = L.groups;
  const filtering = !!(LIB.search || (toolbarShown() && L.tagFilter));
  const buckets = new Map(groups.map((g) => [g.id, []]));
  const loose = [];
  for (const i of shown) {
    const g = peekMeta(i.id).group;
    (buckets.get(g) || loose).push(i);
  }
  const section = (group, items) => {
    const wrap = el('div', { className: 'lib-group' + (group && group.collapsed ? ' collapsed' : '') });
    if (groups.length) {
      const head = el('div', { className: 'lib-group-head' });
      if (group) {
        head.append(el('button', { className: 'link', onclick: () => { group.collapsed = !group.collapsed; saveSettingsSoon(); wrap.classList.toggle('collapsed', group.collapsed); } }, el('span', { className: 'chev', textContent: '▾' })),
          el('h3', { textContent: group.name }), el('span', { className: 'count', textContent: `(${items.length})` }), el('span', { className: 'grow' }),
          el('button', { className: 'm-icon-btn', title: 'Rename group', textContent: '✎', onclick: () => renameGroup(group) }),
          el('button', { className: 'm-icon-btn del', title: 'Delete group', textContent: '✕', onclick: () => deleteGroup(group) }));
      } else {
        head.append(el('h3', { textContent: 'Ungrouped' }), el('span', { className: 'count', textContent: `(${items.length})` }));
      }
      for (const target of [head]) {
        target.ondragover = (e) => { if (LIB.dragId) { e.preventDefault(); target.classList.add('drop'); } };
        target.ondragleave = () => target.classList.remove('drop');
        target.ondrop = (e) => { e.preventDefault(); target.classList.remove('drop'); dropOnGroup(group ? group.id : null); };
      }
      wrap.append(head);
    }
    const box = el('div', { className: 'lib-items ' + L.view });
    if (L.view === 'cards' && !group) box.append(...items.map(libCard), ...(filtering ? [] : [newCard()]));
    else if (L.view === 'cards') box.append(...items.map(libCard));
    else box.append(...items.map((i) => libRow(i, L.view === 'compact')));
    if (!items.length && (group || (L.view !== 'cards'))) box.append(el('div', { className: 'lib-empty', textContent: filtering ? 'No matches.' : (group ? 'Drop instances here.' : '') }));
    box.ondragover = (e) => { if (LIB.dragId && !items.length) { e.preventDefault(); box.classList.add('drop'); } };
    box.ondragleave = () => box.classList.remove('drop');
    box.ondrop = (e) => { if (!items.length) { e.preventDefault(); box.classList.remove('drop'); dropOnGroup(group ? group.id : null); } };
    wrap.append(box);
    return wrap;
  };
  for (const g of groups) grid.append(section(g, buckets.get(g.id)));
  if (loose.length || !groups.length || !filtering) grid.append(section(null, loose));
  if (L.view !== 'cards' && !groups.length) grid.append(el('button', { className: 'm-btn', style: 'margin-top:12px', textContent: '+ New instance', onclick: openNew }));
  renderBedrockSection(grid);
}

const newCard = () => el('button', { className: 'new-card', onclick: openNew }, el('span', { textContent: '+' }), 'New instance');
const chip = (text) => el('span', { className: 'chip', textContent: text });

function instStats(i, fields) {
  const parts = [];
  if (fields.includes('playtime')) { const p = fmtPlaytime(i.played_secs); if (p) parts.push(t('Played {0}', [p])); }
  if (fields.includes('lastPlayed') && i.last_played) parts.push(t('Last played {0}', [new Date(i.last_played * 1000).toLocaleDateString(locale())]));
  return parts;
}

function wireItem(node, i) {
  node.draggable = true;
  node.dataset.id = i.id;
  node.oncontextmenu = (e) => { e.preventDefault(); showCtx(e.clientX, e.clientY, i); };
  node.ondragstart = (e) => { LIB.dragId = i.id; e.dataTransfer.effectAllowed = 'move'; e.dataTransfer.setData('text/plain', i.id); node.classList.add('dragging'); };
  node.ondragend = () => { LIB.dragId = null; node.classList.remove('dragging'); document.querySelectorAll('.over, .drop').forEach((n) => n.classList.remove('over', 'drop')); };
  node.ondragover = (e) => { if (LIB.dragId && LIB.dragId !== i.id) { e.preventDefault(); e.stopPropagation(); node.classList.add('over'); } };
  node.ondragleave = () => node.classList.remove('over');
  node.ondrop = (e) => { e.preventDefault(); e.stopPropagation(); node.classList.remove('over'); dropBefore(i.id); };
}

function favButton(i) {
  const on = !!peekMeta(i.id).favorite;
  return el('button', { className: 'fav' + (on ? ' on' : ''), textContent: on ? '★' : '☆', title: on ? 'Remove from favorites' : 'Add to favorites', onclick: (e) => { e.stopPropagation(); toggleFavorite(i.id); } });
}

function libCard(i) {
  const m = peekMeta(i.id);
  const fields = S.data.library.cardFields;
  const chips = [];
  if (fields.includes('version')) chips.push(chip(i.mc_version));
  if (fields.includes('loader')) chips.push(chip(loaderLabel(i)));
  const stats = instStats(i, fields);
  const card = el('div', { className: 'card', onclick: () => openDetail(i.id) },
    favButton(i),
    el('div', { className: 'cover', style: coverCss(i.id), textContent: icons[i.id] ? '' : (i.name[0] || '?').toUpperCase() }),
    el('div', { className: 'body' },
      el('h3', { textContent: i.name, title: i.name }),
      ...(chips.length ? [el('div', { className: 'chips' }, ...chips)] : []),
      ...((m.tags || []).length ? [el('div', { className: 'tags' }, ...m.tags.map((x) => el('span', { className: 'tag', textContent: x })))] : []),
      ...stats.map((s) => el('div', { className: 'stat', textContent: s })),
      playButton(i.id)),
    dupButton(i), delButton(i));
  if (m.accent) card.style.cssText = accentStyle(m.accent);
  wireItem(card, i);
  return card;
}

function libRow(i, compact) {
  const m = peekMeta(i.id);
  const fields = S.data.library.cardFields;
  const meta = [];
  if (fields.includes('version')) meta.push(chip(i.mc_version));
  if (fields.includes('loader')) meta.push(chip(loaderLabel(i)));
  for (const s of instStats(i, fields)) meta.push(el('span', { textContent: s }));
  for (const x of m.tags || []) meta.push(el('span', { className: 'tag', textContent: x }));
  const ico = el('div', { className: 'ico', textContent: icons[i.id] ? '' : (i.name[0] || '?').toUpperCase() });
  ico.style.cssText = coverCss(i.id);
  const row = el('div', { className: 'lib-row', onclick: () => openDetail(i.id) },
    ico,
    el('div', { className: 'nm', textContent: i.name, title: i.name }),
    el('div', { className: 'meta' }, ...meta),
    el('div', { className: 'meta' }, favButton(i), playButton(i.id)));
  if (m.accent) row.style.cssText = accentStyle(m.accent);
  wireItem(row, i);
  return row;
}

function toggleFavorite(id) {
  const m = instMeta(id);
  m.favorite = !m.favorite;
  saveSettingsSoon();
  renderLibraryItems();
}

// ---------- groups and ordering ----------
async function newGroup() {
  const name = await promptDialog('New group', '');
  if (!name) return;
  S.data.library.groups.push({ id: 'g' + Date.now().toString(36), name, collapsed: false });
  saveSettingsSoon();
  renderLibraryItems();
}

async function renameGroup(g) {
  const name = await promptDialog('Rename group', g.name);
  if (!name) return;
  g.name = name;
  saveSettingsSoon();
  renderLibraryItems();
}

async function deleteGroup(g) {
  if (!(await confirmDialog(t('Delete group "{0}"?', [g.name]), 'The instances stay and move to "Ungrouped".', 'Delete', 'delete'))) return;
  S.data.library.groups = S.data.library.groups.filter((x) => x.id !== g.id);
  for (const m of Object.values(S.data.instances)) if (m.group === g.id) delete m.group;
  saveSettingsSoon();
  renderLibraryItems();
}

function setGroup(id, groupId) {
  const m = instMeta(id);
  if (groupId) m.group = groupId; else delete m.group;
  saveSettingsSoon();
  renderLibraryItems();
}

function dropOnGroup(groupId) {
  const id = LIB.dragId;
  LIB.dragId = null;
  if (id) setGroup(id, groupId);
}

// Moves the dragged instance in front of `targetId` (and into its group) and switches to manual order.
function dropBefore(targetId) {
  const id = LIB.dragId;
  LIB.dragId = null;
  if (!id || id === targetId) return;
  const ids = sortedInstances(LIB.list).map((i) => i.id).filter((x) => x !== id);
  ids.splice(Math.max(0, ids.indexOf(targetId)), 0, id);
  S.data.library.order = ids;
  const g = peekMeta(targetId).group;
  const m = instMeta(id);
  if (g) m.group = g; else delete m.group;
  if (S.data.library.sortBy !== 'manual') { S.data.library.sortBy = 'manual'; toast(t('Sorting switched to manual order')); }
  saveSettingsSoon();
  renderLibrary();
}

// ---------- context menu ----------
function hideCtx() { $('#ctx').hidden = true; }
document.addEventListener('mousedown', (e) => { if (!$('#ctx').hidden && !$('#ctx').contains(e.target)) hideCtx(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') hideCtx(); });
window.addEventListener('blur', hideCtx);

function pinToggle(id) {
  const pins = S.data.sidebar.pinnedInstances;
  S.data.sidebar.pinnedInstances = pins.includes(id) ? pins.filter((x) => x !== id) : [...pins, id];
  saveSettingsSoon();
  buildPins();
}

async function openInstanceTab(id, tab) {
  await openModern(id);
  setMTab(tab);
}

function showCtx(x, y, i) {
  const m = peekMeta(i.id);
  const pinned = S.data.sidebar.pinnedInstances.includes(i.id);
  const run = games[i.id];
  const item = (label, fn, cls = '') => el('button', { className: cls, textContent: label, onclick: () => { hideCtx(); fn(); } });
  const groups = S.data.library.groups;
  const menu = $('#ctx');
  menu.replaceChildren(
    item(run === 'running' ? 'Stop' : 'Play', () => toggleGame(i.id)),
    item('Open', () => openDetail(i.id)),
    el('div', { className: 'sep' }),
    item(m.favorite ? 'Remove from favorites' : 'Add to favorites', () => toggleFavorite(i.id)),
    item(pinned ? 'Unpin from sidebar' : 'Pin to sidebar', () => pinToggle(i.id)),
    item('Edit look and tags…', () => openInstanceTab(i.id, 'options')),
    item('Add favorites…', () => offerFavorites(i, { force: true })),
    ...(groups.length ? [el('div', { className: 'sep' }), el('div', { className: 'lbl', textContent: 'Move to group' }),
      ...groups.map((g) => item((m.group === g.id ? '✓ ' : '') + g.name, () => setGroup(i.id, g.id))),
      item((m.group ? '' : '✓ ') + tr('Ungrouped'), () => setGroup(i.id, null))] : []),
    el('div', { className: 'sep' }),
    item('Duplicate', () => duplicateInstance(i.id)),
    item('Delete', () => remove(i), 'danger-t'));
  menu.hidden = false;
  const r = menu.getBoundingClientRect();
  menu.style.left = Math.max(4, Math.min(x, innerWidth - r.width - 4)) + 'px';
  menu.style.top = Math.max(4, Math.min(y, innerHeight - r.height - 4)) + 'px';
}

// ---------- home layout ----------
// Home blocks. The two newer ones start hidden so the home page of existing users does not change.
const HOME_IDS = ['recent', 'updates', 'packs', 'favinst', 'stats'];
const HOME_OFF = ['favinst', 'stats'];

function applyHomeLayout() {
  const box = $('#homeBlocks');
  for (const s of normalizeList(S.data.home.sections, HOME_IDS, HOME_OFF)) {
    const n = box.querySelector(`[data-section="${s.id}"]`);
    if (!n) continue;
    n.style.display = s.visible ? '' : 'none';
    box.append(n);
  }
}

// ---------- instance page ----------
const ALL_MTABS = ['content', 'worlds', 'screenshots', 'files', 'logs', 'options'];

function visibleMTabs() {
  const set = new Set(S.data.instancePage.visibleTabs);
  set.add('options'); // the options tab holds delete and settings, it always stays
  const list = ALL_MTABS.filter((x) => set.has(x));
  return list.length > 1 ? list : ['content', 'options'];
}

function defaultMTab() {
  const want = S.data.instancePage.defaultTab;
  return visibleMTabs().includes(want) ? want : visibleMTabs()[0];
}

function applyInstanceTabs() {
  const vis = visibleMTabs();
  document.querySelectorAll('.m-tab').forEach((b) => { b.style.display = vis.includes(b.dataset.mtab) ? '' : 'none'; });
}

function decorateMHeader(i) {
  const m = peekMeta(i.id);
  const page = $('#tab-mdetail');
  for (const k of ['--accent', '--accent2', '--accent-dark', '--on-accent']) page.style.removeProperty(k);
  if (m.accent) setVars(accentVars(m.accent), page);
  const look = validLook(m.look);
  page.style.backgroundImage = look && look.page
    ? `linear-gradient(135deg, color-mix(in srgb, ${look.a} 16%, transparent), color-mix(in srgb, ${look.b} 16%, transparent))` : '';
  const play = $('#mPlay');
  if (play) {
    for (const c of [...play.classList]) if (c.startsWith('pbi-')) play.classList.remove(c);
    if (['solid', 'gradient', 'outline', 'pill'].includes(m.playStyle)) play.classList.add('pbi-' + m.playStyle);
  }
  const header = document.querySelector('.m-header');
  header.querySelector('.m-bannerbg')?.remove();
  if (look && look.on) {
    const bg = el('div', { className: 'm-bannerbg' });
    bg.style.backgroundImage = `linear-gradient(135deg, ${look.a}, ${look.b})`;
    header.prepend(bg);
  } else if (S.data.appearance.background.instanceBanner && icons[i.id]) {
    const bg = el('div', { className: 'm-bannerbg' });
    bg.style.backgroundImage = `url("${icons[i.id]}")`;
    header.prepend(bg);
  }
  let tags = $('#mTags');
  if (!tags) { tags = el('div', { className: 'm-tags', id: 'mTags' }); $('#mMeta').after(tags); }
  tags.replaceChildren(...(m.tags || []).map((x) => el('span', { className: 'tag', textContent: x })));
}
