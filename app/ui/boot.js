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
  showAccount();
  loadClientId();
  const start = S.data.home.startTab;
  showTab(['home', 'instances', 'discover'].includes(start) ? start : 'home');
  scheduleUpdateChecks();
  initialUpdateCheck();
  window.addEventListener('beforeunload', () => { flushSettings(); });
})();
