// Search lists. Default: endless scrolling, the next page loads shortly before the end of the list is reached.
// Alternative (settings > Interface > Search results): numbered pages.

const searchMode = () => (S.data.search && S.data.search.mode === 'pages' ? 'pages' : 'infinite');

function scrollParent(node) {
  for (let p = node && node.parentElement; p; p = p.parentElement) {
    const o = getComputedStyle(p).overflowY;
    if (o === 'auto' || o === 'scroll') return p;
  }
  return null;
}

// `fetchPage(page)` returns { hits, total_hits }.
// `render(feed, from)` draws feed.hits from index `from` on (0 = draw everything again) and ends with feed.finish(box, pagerBox).
// While scrolling only new rows are appended, so the rows that are already there are never rebuilt.
function createFeed({ fetchPage, render, size }) {
  const f = { hits: [], page: 1, total: 0, lastCount: 1, loading: false, loaded: false, error: null, token: 0, io: null };
  const cap = () => Math.min(f.total, 9900); // Modrinth only serves the first 10,000 results
  f.hasMore = () => searchMode() === 'infinite' && f.loaded && f.hits.length < cap() && f.lastCount > 0;

  async function load(page, append) {
    const token = ++f.token;
    f.loading = true;
    f.error = null;
    let res;
    try { res = await fetchPage(page); } catch (e) {
      if (token !== f.token) return;
      f.loading = false;
      f.error = String(e);
      render(f, append ? f.hits.length : 0);
      return;
    }
    if (token !== f.token) return;
    f.loading = false;
    f.loaded = true;
    f.page = page;
    f.total = res.total_hits;
    f.lastCount = res.hits.length;
    const from = append ? f.hits.length : 0;
    f.hits = append ? f.hits.concat(res.hits) : res.hits;
    render(f, from);
  }

  f.reset = () => {
    f.io && f.io.disconnect();
    f.hits = []; f.loaded = false; f.error = null; f.total = 0; f.lastCount = 1; f.page = 1;
    return load(1, false);
  };
  f.goto = (n) => load(n, false);
  f.more = () => (f.loading || !f.hasMore() ? undefined : load(f.page + 1, true));
  f.retry = () => load(f.page + 1, true);

  // First thing render() does with the list: clear it, or (when appending) only remove the old trigger.
  f.begin = (box, from) => {
    if (from > 0) box.querySelectorAll('.sentinel').forEach((n) => n.remove());
    else box.replaceChildren();
  };

  // Called at the end of render(): puts the "load more" trigger or the page numbers below the list.
  f.finish = (box, pagerBox) => {
    f.io && f.io.disconnect();
    if (searchMode() === 'pages') {
      renderPagerInto(pagerBox, f.page, f.total, (n) => { f.goto(n); box.scrollTop = 0; const sp = scrollParent(box); if (sp) sp.scrollTop = 0; }, size ? size() : PAGE);
      return;
    }
    pagerBox.replaceChildren();
    if (f.error && f.hits.length) {
      box.append(el('div', { className: 'sentinel' }, el('span', { textContent: 'Could not load more results.' }), el('button', { className: 'm-btn', textContent: 'Try again', onclick: f.retry })));
      return;
    }
    if (!f.hasMore()) return;
    // idle: an empty strip; "Loading…" only shows while a page is really being fetched
    const s = el('div', { className: 'sentinel' });
    box.append(s);
    if (typeof IntersectionObserver !== 'function') {
      s.replaceChildren(el('button', { className: 'm-btn', textContent: 'Load more', onclick: () => f.more() }));
      return;
    }
    f.io = new IntersectionObserver((entries) => {
      if (f.loading || !entries.some((e) => e.isIntersecting)) return;
      f.io.disconnect();
      s.textContent = tr('Loading…');
      f.more();
    }, { root: scrollParent(box), rootMargin: '0px 0px 900px 0px' });
    f.io.observe(s);
  };
  return f;
}

const noteEl = (text) => el('p', { className: 'note', textContent: text });
