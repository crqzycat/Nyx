// Start-up order: settings first, so the first frame already has the right theme and language.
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
  showAccount();
  loadClientId();
  const start = S.data.home.startTab;
  showTab(['home', 'instances', 'discover'].includes(start) ? start : 'home');
  scheduleUpdateChecks();
  initialUpdateCheck();
  window.addEventListener('beforeunload', () => { flushSettings(); });
})();
