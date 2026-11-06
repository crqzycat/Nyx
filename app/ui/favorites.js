// Favorites: mods, resource packs and shaders you want in every new instance.
// They are stored in settings.json (favorites.items) and added right after an instance is created.
// Datapacks belong to a world, and a new instance has none, so they are not part of this.

const FAV_KINDS = [['mod', 'Mods'], ['resourcepack', 'Resource packs'], ['shader', 'Shaders']];
const favKindOk = (kind) => FAV_KINDS.some(([k]) => k === kind);
const favList = () => S.data.favorites.items;
const favFind = (projectId) => favList().find((f) => f.projectId === projectId);

// Drops anything in settings.json that is not a valid entry, so a hand-edited file cannot break the UI.
function sanitizeFavorites() {
  const f = S.data.favorites;
  if (!f || typeof f !== 'object') { S.data.favorites = { items: [], onCreate: 'ask' }; return; }
  const seen = new Set();
  f.items = (Array.isArray(f.items) ? f.items : []).filter((x) => {
    const ok = x && typeof x.projectId === 'string' && /^[A-Za-z0-9]{1,32}$/.test(x.projectId) && favKindOk(x.kind) && typeof x.title === 'string' && !seen.has(x.projectId);
    if (ok) seen.add(x.projectId);
    return ok;
  }).slice(0, 300).map((x) => ({
    projectId: x.projectId, kind: x.kind, title: x.title.slice(0, 80),
    icon: typeof x.icon === 'string' && /^https:\/\//.test(x.icon) ? x.icon.slice(0, 300) : '', slug: typeof x.slug === 'string' ? x.slug.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 64) : '',
  }));
  if (!['ask', 'always', 'never'].includes(f.onCreate)) f.onCreate = 'ask';
}

// `project` is a Modrinth hit ({ project_id, title, icon_url, slug }).
function favToggle(project, kind) {
  const have = favFind(project.project_id);
  if (have) {
    S.data.favorites.items = favList().filter((f) => f.projectId !== project.project_id);
    toast(t('Removed "{0}" from your favorites', [project.title]));
  } else {
    S.data.favorites.items.push({
      projectId: project.project_id, kind, title: String(project.title || '').slice(0, 80),
      icon: /^https:\/\//.test(project.icon_url || '') ? project.icon_url : '', slug: project.slug || '',
    });
    toast(t('Added "{0}" to your favorites', [project.title]));
  }
  saveSettingsSoon();
  return !have;
}

function favStar(project, kind) {
  const b = el('button', { className: 'm-icon-btn fav-star' });
  const paint = () => {
    const on = !!favFind(project.project_id);
    b.textContent = on ? '★' : '☆';
    b.classList.toggle('on', on);
    b.title = tr(on ? 'Remove from favorites' : 'Add to favorites');
  };
  b.onclick = (e) => { e.stopPropagation(); favToggle(project, kind); paint(); };
  paint();
  return b;
}

// ---------- settings tab ----------
const FAV_MODES = [['ask', 'Ask me'], ['always', 'Add automatically'], ['never', 'Do nothing']];
const FAV = { kind: 'mod', token: 0, timer: null, page: 1 };

function buildFavorites(box) {
  const list = el('div', { className: 'fav-lists' });
  const renderList = () => {
    list.replaceChildren();
    if (!favList().length) { list.append(el('div', { className: 'note', textContent: 'No favorites yet. Search below or tap the star next to any mod, resource pack or shader.' })); return; }
    for (const [kind, label] of FAV_KINDS) {
      const items = favList().filter((f) => f.kind === kind);
      if (!items.length) continue;
      list.append(el('div', { className: 'fav-kind' }, el('span', { textContent: label }), el('span', { className: 'count', textContent: `(${items.length})` })));
      for (const f of items) {
        list.append(el('div', { className: 'item' }, icon(f.icon),
          el('div', { className: 'grow' }, el('div', { className: 't', textContent: f.title })),
          el('button', { className: 'm-btn', textContent: 'View', onclick: () => invoke('open_url', { url: `https://modrinth.com/${kind}/${f.slug || f.projectId}` }).catch((e) => setStatus(String(e), true)) }),
          el('button', { className: 'm-icon-btn del', textContent: '✕', title: 'Remove from favorites', onclick: () => { S.data.favorites.items = favList().filter((x) => x.projectId !== f.projectId); saveSettingsSoon(); renderList(); runSearch(); } })));
      }
    }
  };

  const results = el('div', { className: 'fav-results' });
  const runSearch = async () => {
    const token = ++FAV.token;
    results.replaceChildren(el('div', { className: 'note', textContent: 'Searching…' }));
    let hits = [];
    let total = 0;
    try {
      const res = await invoke('discover_search', { projectType: FAV.kind, query: input.value.trim(), mcVersion: null, loader: null, sort: null, offset: (FAV.page - 1) * PAGE });
      hits = res.hits;
      total = res.total_hits;
    } catch (e) {
      if (token === FAV.token) results.replaceChildren(el('div', { className: 'note', textContent: String(e) }));
      return;
    }
    if (token !== FAV.token) return;
    renderPagerInto(pager, FAV.page, total, (n) => { FAV.page = n; runSearch(); results.scrollIntoView?.({ block: 'nearest' }); });
    results.replaceChildren(...(hits.length ? hits.map((h) => {
      const row = el('div', { className: 'item' }, icon(h.icon_url),
        el('div', { className: 'grow' }, el('div', { className: 't', textContent: h.title }),
          el('div', { className: 'd', textContent: t('by {0} · {1} downloads', [h.author, fmtCount(h.downloads)]) })));
      const add = el('button', { className: 'm-btn' });
      const paint = () => { add.textContent = tr(favFind(h.project_id) ? '★ Favorite' : '☆ Add'); add.classList.toggle('accent', !!favFind(h.project_id)); };
      add.onclick = () => { favToggle(h, FAV.kind); paint(); renderList(); };
      paint();
      row.append(add);
      return row;
    }) : [el('div', { className: 'note', textContent: 'Nothing found.' })]));
  };
  const pager = el('div', { className: 'pager' });
  const kindSel = el('select', { onchange: (e) => { FAV.kind = e.target.value; FAV.page = 1; runSearch(); } }, ...FAV_KINDS.map(([v, l]) => el('option', { value: v, textContent: l })));
  kindSel.value = FAV.kind;
  const input = el('input', { type: 'search', placeholder: 'Search Modrinth…', oninput: () => { clearTimeout(FAV.timer); FAV.timer = setTimeout(() => { FAV.page = 1; runSearch(); }, 350); } });

  box.replaceChildren(
    panel('When you create an instance',
      selCtl('Your favorites', 'favorites.onCreate', FAV_MODES.map(([v, l]) => [v, tr(l)]), null,
        'Favorites are added right after the instance is created. Only those that exist for its Minecraft version and loader are installed.')),
    panel('Your favorites', list),
    panel('Add favorites', el('div', { className: 'fav-search' }, kindSel, input), results, pager));
  renderList();
  runSearch();
}

// ---------- adding favorites to an instance ----------
const favUsable = (f, inst) => f.kind !== 'mod' || inst.loader !== 'vanilla';

async function runFavorites(inst, items) {
  const done = [], failed = [];
  let n = 0;
  for (const f of items) {
    setStatus(t('Adding favorites to {0}: {1}/{2} ({3})', [inst.name, ++n, items.length, f.title]));
    try {
      const added = await invoke('install_mod', { id: inst.id, kind: f.kind, world: null, projectId: f.projectId });
      done.push({ f, added });
    } catch (e) {
      const msg = String(e);
      failed.push({ f, reason: /compatible|no version|supported|not found|404/i.test(msg) ? t('Not available for Minecraft {0} with {1}', [inst.mc_version, loaderLabel(inst)]) : msg });
    }
  }
  const ok = done.length;
  setStatus(failed.length ? t('Added {0} of {1} favorites to {2}', [ok, items.length, inst.name]) : t('Added {0} favorites to {1}', [ok, inst.name]), false);
  if (failed.length) showFavResults(inst, done, failed); else toast(t('Added {0} favorites to {1}', [ok, inst.name]));
  if (M.inst && M.inst.id === inst.id && currentTab === 'mdetail') loadContent({ check: false });
}

function showFavResults(inst, done, failed) {
  const d = $('#favDialog');
  $('#favBody').replaceChildren(
    el('h3', { textContent: t('Favorites for {0}', [inst.name]) }),
    el('div', { className: 'note', textContent: t('{0} added, {1} not available.', [done.length, failed.length]) }),
    el('div', { className: 'fav-lists' },
      ...failed.map(({ f, reason }) => el('div', { className: 'item' }, icon(f.icon), el('div', { className: 'grow' }, el('div', { className: 't', textContent: f.title }), el('div', { className: 'd', textContent: reason })))),
      ...done.map(({ f }) => el('div', { className: 'item ok' }, icon(f.icon), el('div', { className: 'grow' }, el('div', { className: 't', textContent: f.title }), el('div', { className: 'd', textContent: 'Added' }))))),
    el('div', { className: 'row' }, el('button', { className: 'primary', textContent: 'OK', onclick: () => d.close() })));
  d.onclose = null;
  d.oncancel = null;
  d.showModal();
}

// Asks (or not, see the setting) and then installs. `force` is used by "Add favorites…" in the library menu.
async function offerFavorites(inst, { force = false } = {}) {
  const items = favList();
  const mode = S.data.favorites.onCreate;
  if (!items.length) { if (force) toast(t('You have no favorites yet. Add some under Settings > Favorites.')); return; }
  if (!force && mode === 'never') return;
  const usable = items.filter((f) => favUsable(f, inst));
  if (!force && mode === 'always') { if (usable.length) await runFavorites(inst, usable); return; }

  const d = $('#favDialog');
  const checks = new Map();
  const rows = [];
  for (const [kind, label] of FAV_KINDS) {
    const group = items.filter((f) => f.kind === kind);
    if (!group.length) continue;
    rows.push(el('div', { className: 'fav-kind' }, el('span', { textContent: label }), el('span', { className: 'count', textContent: `(${group.length})` })));
    for (const f of group) {
      const ok = favUsable(f, inst);
      const cb = el('input', { type: 'checkbox', checked: ok, disabled: !ok });
      checks.set(f, cb);
      rows.push(el('label', { className: 'item' + (ok ? '' : ' off') }, cb, icon(f.icon),
        el('div', { className: 'grow' }, el('div', { className: 't', textContent: f.title }), ...(ok ? [] : [el('div', { className: 'd', textContent: 'needs a mod loader' })]))));
    }
  }
  const remember = el('input', { type: 'checkbox' });
  const finish = (go) => {
    if (!force && remember.checked) setCfg('favorites.onCreate', go ? 'always' : 'never');
    d.close();
    if (go) runFavorites(inst, [...checks].filter(([, cb]) => cb.checked && !cb.disabled).map(([f]) => f));
  };
  const addBtn = el('button', { className: 'primary', textContent: 'Add selected', onclick: () => finish(true) });
  const refreshBtn = () => { const n = [...checks.values()].filter((cb) => cb.checked).length; addBtn.disabled = !n; addBtn.textContent = tr('Add selected') + (n ? ` (${n})` : ''); };
  for (const cb of checks.values()) cb.onchange = refreshBtn;
  $('#favBody').replaceChildren(
    el('h3', { textContent: 'Add your favorites?' }),
    el('div', { className: 'note', textContent: t('Add your favorites to {0}? Only those that exist for Minecraft {1} with {2} are installed.', [inst.name, inst.mc_version, loaderLabel(inst)]) }),
    el('div', { className: 'fav-lists scroll' }, ...rows),
    ...(force ? [] : [el('label', { className: 'check' }, remember, el('span', { textContent: 'Remember my choice (change it in Settings > Favorites)' }))]),
    el('div', { className: 'row' }, el('button', { textContent: 'Skip', onclick: () => finish(false) }), addBtn));
  refreshBtn();
  d.oncancel = null;
  d.onclose = null;
  d.showModal();
}
