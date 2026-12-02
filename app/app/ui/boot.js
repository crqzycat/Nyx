// Start-up order: settings first, so the first frame already has the right theme and language.
// After a launcher update with a new Nyx-Mod: ask once whether to add it to all Fabric instances.
async function askNyxMod() {
  try {
    const st = await invoke('nyx_mod_status');
    if (!st.ask) return;
    const yes = await confirmDialog(
      'Nyx-Mod',
      `Nyx-Mod ${st.version} is ready. Add it to all your Fabric instances? You can do this later in Settings → General.`,
      'Add',
    );
    const report = await invoke('nyx_mod_answer', { add: yes });
    if (yes) setStatus(nyxModSummary(report), report.failed.length > 0);
  } catch (e) { setStatus(String(e), true); }
}

// Once after the update: asks whether the instances that exist already take part in the new shared sync.
// Yes: they take part and keep their settings. No: they have no sync until it is switched on in their options.
async function migrateInstanceSync() {
  const s = S.data.instanceSync;
  if (!s || (s.schema || 1) >= 2) return;
  let all = [];
  try { all = await invoke('list_instances'); } catch (e) { return; }
  if (all.length) {
    const yes = await confirmDialog(
      'Instance sync',
      'Should your existing instances take part in the new sync? Their settings stay as they are. If you answer No, they have no sync until you switch it on in their options.',
      'Yes, take part',
    );
    setCfg('instanceSync.joined', yes ? all.map((i) => i.id) : []);
    const cats = (S.data.instanceSync.categories || []).flatMap((c) => (c === 'options' ? ['options_keys', 'options_video', 'options_sound'] : [c]));
    setCfg('instanceSync.categories', [...new Set(cats)]);
  }
  setCfg('instanceSync.schema', 2);
}

(async function boot() {
  indexStatic(); // remember the English text of the static markup
  await loadSettings();
  sanitizeFavorites();
  if (S.firstRun && (navigator.language || '').toLowerCase().startsWith('de')) S.data.language = 'de';
  setLanguage(S.data.language);
  await loadThemes();
  applyAppearance();
  buildNav();
  initSysMem();
  if (S.notice) setStatus(S.notice, true);
  await refresh().catch((e) => setStatus(String(e), true));
  askNyxMod();
  migrateInstanceSync();
  showAccount();
  loadClientId();
  const start = S.data.home.startTab;
  showTab(['home', 'instances', 'discover'].includes(start) ? start : 'home');
  scheduleUpdateChecks();
  initialUpdateCheck();
  window.addEventListener('beforeunload', () => { flushSettings(); });
})();
