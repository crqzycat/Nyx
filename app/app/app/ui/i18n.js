// Minimal i18n: the English text is the key. `I18N.de` (i18n.de.js) maps it to German.
//   t('Updated {n} mods', { n })   text with variables
//   tr(text)                       plain UI text; user content must never go through it
// Static markup is translated by retranslateStatic(); dynamic parts are re-rendered on a language change.

const I18N = { lang: 'en', de: {}, missing: new Set(), staticNodes: [], staticAttrs: [] };
const LANGS = { en: 'English', de: 'Deutsch' };

function t(key, vars) {
  let s = key;
  if (I18N.lang !== 'en') {
    const hit = I18N[I18N.lang] && I18N[I18N.lang][key];
    if (hit !== undefined) s = hit;
    else if (/[A-Za-z]{3}/.test(key)) I18N.missing.add(key);
  }
  return vars ? s.replace(/\{(\w+)\}/g, (_, k) => (k in vars ? vars[k] : `{${k}}`)) : s;
}

function tr(s) {
  if (typeof s !== 'string' || I18N.lang === 'en') return s;
  const dict = I18N[I18N.lang];
  return dict && dict[s] !== undefined ? dict[s] : s;
}

const locale = () => (I18N.lang === 'de' ? 'de-DE' : 'en-US');

// Remember the original English text of everything that is already in the page.
function indexStatic(root = document.body) {
  const w = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let n;
  while ((n = w.nextNode())) {
    const p = n.parentNode;
    if (!p || /^(SCRIPT|STYLE|TEXTAREA)$/.test(p.nodeName)) continue;
    if (n.nodeValue.trim()) I18N.staticNodes.push({ node: n, orig: n.nodeValue.trim() });
  }
  for (const el of root.querySelectorAll('[title], [placeholder]')) {
    for (const attr of ['title', 'placeholder']) {
      if (el.hasAttribute(attr) && el.getAttribute(attr).trim()) I18N.staticAttrs.push({ el, attr, orig: el.getAttribute(attr) });
    }
  }
}

function retranslateStatic() {
  for (const { node, orig } of I18N.staticNodes) {
    const v = node.nodeValue;
    const lead = v.match(/^\s*/)[0], trail = v.match(/\s*$/)[0];
    node.nodeValue = lead + tr(orig) + trail;
  }
  for (const { el, attr, orig } of I18N.staticAttrs) el.setAttribute(attr, tr(orig));
}

function setLanguage(lang) {
  I18N.lang = LANGS[lang] ? lang : 'en';
  document.documentElement.lang = I18N.lang;
  retranslateStatic();
}
