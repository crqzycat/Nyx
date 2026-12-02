// Modrinth-style search filters: categories (click = include, Shift+click or right click = exclude),
// loaders, environment (client / server), game version, snapshots and open source.
// `createFilters` returns a small controller; `facets()` gives the groups for the Modrinth search.

const MR = { tags: null };

function mrTags() {
  if (!MR.tags) MR.tags = invoke('modrinth_tags').catch((e) => { MR.tags = null; throw e; });
  return MR.tags;
}

const MR_HEADERS = { categories: 'Categories', features: 'Features', resolutions: 'Resolution', 'performance impact': 'Performance impact' };
const MR_LOADER_SKIP = ['datapack', 'minecraft'];
const MR_LOADER_TYPES = ['mod', 'modpack', 'shader'];
const MR_ENV_TYPES = ['mod', 'modpack'];

function mrLabel(name) {
  const s = String(name).replace(/-/g, ' ');
  return s.charAt(0).toUpperCase() + s.slice(1);
}

// Fills a version <select>: releases only, or snapshots as well. Keeps the current choice if it is still there.
async function mrFillVersions(sel, snapshots) {
  const keep = sel.value;
  let list = [];
  try { list = (await mrTags()).game_versions; } catch (e) { return; }
  const shown = list.filter((v) => snapshots || v.version_type === 'release').map((v) => v.version);
  sel.replaceChildren(el('option', { value: '', textContent: tr('Any version') }), ...shown.map((v) => el('option', { value: v, textContent: v })));
  if (keep && shown.includes(keep)) sel.value = keep;
}

// opts: { box, getType(), withLoader, versionSel, onChange() }
function createFilters(opts) {
  const st = { cats: new Map(), loaders: new Set(), client: false, server: false, open: false, snapshots: false };
  const f = {};

  f.count = () => st.cats.size + st.loaders.size + (st.client ? 1 : 0) + (st.server ? 1 : 0) + (st.open ? 1 : 0)
    + (opts.versionSel && opts.versionSel.value ? 1 : 0);

  f.facets = () => {
    const g = [];
    for (const [v, mode] of st.cats) g.push([mode === 'out' ? `categories!=${v}` : `categories:${v}`]);
    if (st.loaders.size) g.push([...st.loaders].map((l) => `categories:${l}`));
    if (st.client) g.push(['client_side:required', 'client_side:optional']);
    if (st.server) g.push(['server_side:required', 'server_side:optional']);
    if (st.open) g.push(['open_source:true']);
    if (opts.versionSel && opts.versionSel.value) g.push([`versions:${opts.versionSel.value}`]);
    return g;
  };

  // Another project type has other categories, so everything is cleared.
  f.reset = (keepVersion = false) => {
    st.cats.clear(); st.loaders.clear(); st.client = false; st.server = false; st.open = false;
    if (!keepVersion && opts.versionSel) opts.versionSel.value = '';
    f.render();
  };

  const changed = () => { f.render(); opts.onChange && opts.onChange(); };

  const chip = (label, state, onToggle, onExclude) => {
    const b = el('button', {
      className: 'm-chip' + (state === 'in' ? ' active' : state === 'out' ? ' out' : ''),
      textContent: tr(label),
      title: onExclude ? tr('Click to include, Shift+click or right click to exclude') : '',
      onclick: (e) => (onExclude && e.shiftKey ? onExclude() : onToggle()),
    });
    if (onExclude) b.oncontextmenu = (e) => { e.preventDefault(); onExclude(); };
    return b;
  };

  const section = (title, ...nodes) => el('div', { className: 'mr-sec' }, el('div', { className: 'mr-h', textContent: tr(title) }), el('div', { className: 'mr-chips' }, ...nodes));

  f.render = async () => {
    const box = opts.box;
    const type = opts.getType();
    let tags;
    try { tags = await mrTags(); } catch (e) {
      box.replaceChildren(noteEl('Could not load the filters. Are you offline?'));
      return;
    }
    if (type !== opts.getType()) return;
    const parts = [];

    if (MR_ENV_TYPES.includes(type)) {
      parts.push(section('Environment',
        chip('Client', st.client ? 'in' : '', () => { st.client = !st.client; changed(); }),
        chip('Server', st.server ? 'in' : '', () => { st.server = !st.server; changed(); })));
    }

    if (opts.withLoader && MR_LOADER_TYPES.includes(type)) {
      const loaders = tags.loaders.filter((l) => !MR_LOADER_SKIP.includes(l.name) && (l.supported_project_types || []).includes(type));
      if (loaders.length) {
        parts.push(section('Loaders', ...loaders.map((l) => chip(mrLabel(l.name), st.loaders.has(l.name) ? 'in' : '', () => {
          if (st.loaders.has(l.name)) st.loaders.delete(l.name); else st.loaders.add(l.name);
          changed();
        }))));
      }
    }

    const groups = new Map();
    for (const c of tags.categories) {
      if (c.project_type !== type) continue;
      const h = c.header || 'categories';
      if (!groups.has(h)) groups.set(h, []);
      groups.get(h).push(c.name);
    }
    for (const [h, names] of groups) {
      parts.push(section(MR_HEADERS[h] || mrLabel(h), ...names.map((n) => {
        const mode = st.cats.get(n);
        return chip(mrLabel(n), mode || '', () => { if (mode === 'in') st.cats.delete(n); else st.cats.set(n, 'in'); changed(); },
          () => { if (mode === 'out') st.cats.delete(n); else st.cats.set(n, 'out'); changed(); });
      })));
    }

    const extra = [chip('Open source', st.open ? 'in' : '', () => { st.open = !st.open; changed(); })];
    if (opts.versionSel) {
      extra.unshift(chip('Show snapshots', st.snapshots ? 'in' : '', async () => {
        st.snapshots = !st.snapshots;
        await mrFillVersions(opts.versionSel, st.snapshots);
        changed();
      }));
    }
    parts.push(section('Other', ...extra));

    parts.push(el('div', { className: 'mr-foot' },
      el('button', { className: 'm-btn', textContent: tr('Reset filters'), disabled: !f.count(), onclick: () => { f.reset(); opts.onChange && opts.onChange(); } })));
    box.replaceChildren(...parts);
    opts.onCount && opts.onCount(f.count());
  };

  return f;
}

// "Filters (3)" button that shows and hides the panel.
function bindFilterToggle(btn, box, filters) {
  const label = () => {
    const n = filters.count();
    btn.textContent = tr('Filters') + (n ? ` (${n})` : '');
    btn.classList.toggle('active', !box.hidden || n > 0);
  };
  btn.onclick = () => { box.hidden = !box.hidden; if (!box.hidden) filters.render(); label(); };
  return label;
}
