// Crash help: reads the game log and names typical causes (RAM, Java version, mod conflicts…).
// Runs entirely in the UI on top of `read_log` and `list_mods`.

const CRASH_IGNORE_IDS = new Set(['minecraft', 'java', 'fabricloader', 'fabric-loader', 'forge', 'neoforge', 'fml', 'mixin']);
let crashPending = null; // { id, code } of the last crash that was not analysed yet

const crashNorm = (s) => String(s).toLowerCase().replace(/[^a-z0-9]/g, '');

function findModsById(ids, mods) {
  const found = new Map();
  for (const raw of ids) {
    const id = crashNorm(raw);
    if (id.length < 3 || CRASH_IGNORE_IDS.has(String(raw).toLowerCase())) continue;
    const hit = mods.find((m) => crashNorm(m.filename).includes(id));
    if (hit) found.set(hit.filename, hit);
  }
  return [...found.values()];
}

// Mod ids from the package names in the first stack frames after an error.
function idsFromFrames(text) {
  const skip = /^(java|javax|jdk|sun|net\.minecraft|com\.mojang|org\.spongepowered|net\.fabricmc|org\.lwjgl|io\.netty|com\.google|org\.apache|net\.minecraftforge|net\.neoforged|cpw)\./;
  const ids = new Set();
  for (const m of text.matchAll(/^\s+at ([\w.$]+)\(/gm)) {
    const cls = m[1];
    if (skip.test(cls)) continue;
    const seg = cls.split('.');
    for (const s of seg.slice(1, 3)) if (s.length >= 4) ids.add(s);
    if (ids.size >= 6) break;
  }
  return [...ids];
}

function analyzeLog(text) {
  const out = [];
  const add = (key, title, body, ids = [], action = null) => out.push({ key, title, body, ids, action });
  const grab = (re) => [...text.matchAll(re)];

  if (/OutOfMemoryError|GC overhead limit exceeded|Java heap space/.test(text)) {
    add('ram', t('Not enough RAM'),
      t('The game ran out of memory. Give the instance more RAM in its options, and close other programs. Large modpacks and shaders need a lot.'),
      [], 'options');
  }
  if (/Could not reserve enough space|Invalid maximum heap size|Too small maximum heap|Invalid initial heap size/.test(text)) {
    add('heap', t('RAM setting does not work'),
      t('Java could not reserve the configured memory. Lower the RAM value in the instance options. It must fit into your free memory (a 32-bit Java supports only about 1.5 GB).'),
      [], 'options');
  }

  const cls = text.match(/UnsupportedClassVersionError[^\n]*?(?:class file version|version) (\d+)(?:\.\d+)?/);
  const req = text.match(/requires version (\d+)(?:\.\d+)* or later of ['"]?(?:Java|java)/) || text.match(/requires Java (\d+)/i);
  if (cls || req) {
    const need = cls ? Number(cls[1]) - 44 : Number(req[1]);
    add('java', t('Wrong Java version'),
      t('Something in this instance needs Java {0} or newer. Choose a matching Java in the instance options (or let Nyx pick one automatically).', [need]),
      [], 'options');
  }

  // Fabric: incompatible mods block
  const inc = text.indexOf('Incompatible mods found');
  if (inc >= 0) {
    const block = text.slice(inc).split('\n').slice(1, 40);
    const lines = [];
    for (const l of block) {
      if (!l.trim()) { if (lines.length) break; else continue; }
      if (/^\s*(at |Caused by|\[)/.test(l)) break;
      lines.push(l.replace(/^[\s\-\u2022]+/, '').trim().slice(0, 260));
    }
    const ids = lines.flatMap((l) => [...l.matchAll(/\(([a-z0-9_\-.]+)\)/gi)].map((x) => x[1]));
    add('fabric-dep', t('Missing or incompatible mods'),
      t('The mod loader refused to start because of mod requirements:') + '\n' + lines.join('\n'), ids);
  }
  // Forge / NeoForge dependency format
  const fml = grab(/Mod ID: '([^']+)', Requested by: '([^']+)', Expected range: '([^']+)', Actual version: '([^']+)'/g);
  if (fml.length) {
    add('forge-dep', t('Missing or incompatible mods'),
      fml.map((m) => t('{0} needs {1} {2}, installed: {3}', [m[2], m[1], m[3], m[4]])).join('\n'),
      fml.flatMap((m) => [m[1], m[2]]));
  }

  if (/Found duplicate mods?|Duplicate mod/i.test(text)) {
    const ids = grab(/Mod ID '([^']+)'/g).map((m) => m[1]);
    add('dupe', t('Duplicate mods'),
      t('The same mod is installed twice (two different files). Remove one of them.'), ids);
  }

  const ep = grab(/entrypoint stage '[^']+' due to errors, provided by '([^']+)'/g).map((m) => m[1]);
  if (ep.length) {
    add('entry', t('A mod failed while starting'),
      t('The mod {0} threw an error at startup. Update it, check its dependencies, or disable it.', [[...new Set(ep)].join(', ')]), ep);
  }

  const mixin = grab(/Mixin apply failed ([\w.\-]+)\.mixins\.json[^\n]*?from mod ([\w\-]+)/g);
  const mixinAny = /InvalidMixinException|Mixin transformation of .* failed|MixinApplyError|Critical injection failure/.test(text);
  if (mixin.length || mixinAny) {
    const ids = mixin.length ? mixin.map((m) => m[2]) : grab(/([\w\-]+)\.mixins\.json/g).map((m) => m[1]);
    add('mixin', t('Mod conflict (Mixin)'),
      t('A mod could not change the game code. This usually means two mods clash, or a mod does not fit this Minecraft version.'), ids);
  }

  if (/NoSuchMethodError|NoSuchFieldError|NoClassDefFoundError|ClassNotFoundException|AbstractMethodError|IncompatibleClassChangeError/.test(text) && !ep.length && !mixin.length) {
    add('linkage', t('Mod version mismatch'),
      t('A mod uses code that does not exist in this combination of versions. Check that all mods match the instance version and update the mods and their libraries (e.g. Fabric API).'),
      idsFromFrames(text));
  }

  if (/GLFW error|Pixel format not accepted|No OpenGL context|GL_INVALID_OPERATION|WGL: |GLX: |driver does not appear to support OpenGL/.test(text)) {
    add('gl', t('Graphics problem'),
      t('The game could not set up OpenGL. Update your graphics driver, and disable shaders or mods that change rendering to test.'));
  }
  if (/UnsatisfiedLinkError|Failed to locate library|Failed to load native/.test(text)) {
    add('native', t('Native library problem'),
      t('A native library (like LWJGL) could not be loaded. Try launching again so Nyx re-checks the files, and make sure the Java matches your system (64-bit).'));
  }
  if (/No space left on device|not enough space on the disk/i.test(text)) {
    add('disk', t('Disk is full'), t('There is no free space left on the drive. Free some space and start again.'));
  }

  // The deepest "Caused by" is usually the real reason.
  const causes = grab(/^(?:Caused by: )?((?:[\w$]+\.)+[\w$]*(?:Error|Exception)[^\n]*)$/gm).map((m) => m[1].trim());
  const caused = grab(/^Caused by: ([^\n]+)$/gm).map((m) => m[1].trim());
  const root = caused.length ? caused[caused.length - 1] : causes[causes.length - 1];
  return { findings: out, root: root ? root.slice(0, 400) : '' };
}

async function crashShow(inst) {
  const box = $('#mCrash');
  if (!box || !inst) return;
  let text = '';
  try { text = await invoke('read_log', { id: inst.id }); } catch (e) { setStatus(String(e), true); return; }
  let mods = [];
  try { mods = await invoke('list_mods', { id: inst.id, kind: 'mod', world: null }); } catch (e) { /* ignore */ }
  const { findings, root } = analyzeLog(text);
  box.replaceChildren();
  box.style.display = 'block';
  box.appendChild(el('h4', { textContent: t('Crash help') }));
  if (!text.trim()) {
    box.appendChild(el('p', { className: 'note', textContent: t('The log is empty. Start the game first.') }));
    return;
  }
  if (!findings.length) {
    box.appendChild(el('p', { className: 'note', textContent: t('No known cause found. The technical error below may help when you search for it or ask for help.') }));
  }
  for (const f of findings) {
    const row = el('div', { className: 'crash-item' });
    row.appendChild(el('div', { className: 'crash-title', textContent: f.title }));
    row.appendChild(el('div', { className: 'crash-body', textContent: f.body }));
    const involved = findModsById(f.ids, mods);
    if (involved.length) {
      const list = el('div', { className: 'crash-mods' });
      for (const m of involved) {
        const b = el('button', { className: 'm-btn', textContent: m.enabled ? t('Disable {0}', [mName(m)]) : t('{0} is disabled', [mName(m)]) });
        b.disabled = !m.enabled;
        b.onclick = async () => {
          b.disabled = true;
          try {
            await invoke('toggle_mod', { id: inst.id, kind: 'mod', world: null, filename: m.filename, enabled: false });
            b.textContent = t('{0} is disabled', [mName(m)]);
            m.enabled = false;
            m.filename = m.filename.endsWith('.disabled') ? m.filename : m.filename + '.disabled';
          } catch (e) { setStatus(String(e), true); b.disabled = false; }
        };
        list.appendChild(b);
      }
      row.appendChild(list);
    }
    if (f.action === 'options') {
      row.appendChild(el('div', { className: 'crash-mods' }, el('button', { className: 'm-btn', textContent: t('Open options'), onclick: () => setMTab('options') })));
    }
    box.appendChild(row);
  }
  if (root) {
    const row = el('div', { className: 'crash-item' });
    row.appendChild(el('div', { className: 'crash-title', textContent: t('Technical error') }));
    row.appendChild(el('div', { className: 'crash-body mono', textContent: root }));
    box.appendChild(row);
  }
}

$('#mLogAnalyze').onclick = () => crashShow(M.inst);

// After a crash: show the analysis as soon as the log tab opens.
const crashOrigShow = showCrash;
showCrash = function (id, name, code) {
  crashPending = { id, code };
  crashOrigShow(id, name, code);
};
const crashOrigTab = setMTab;
setMTab = function (name) {
  crashOrigTab(name);
  if (name !== 'logs') { const b = $('#mCrash'); if (b) b.style.display = 'none'; return; }
  if (crashPending && M.inst && crashPending.id === M.inst.id) {
    crashPending = null;
    crashShow(M.inst);
  }
};
