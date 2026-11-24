// Launcher self-update. Asks https://nyx-launcher.at/latest.json (see tauri.conf.json > plugins > updater).
// Settings > General > "Launcher updates" chooses the mode (default: manual):
//   manual: when a new version exists, a window asks the user (at the start of the launcher).
//   auto:   the update is installed as soon as no game is running.
// Needs the Tauri updater plugin. Loaded after settingsui.js and before boot.js.
Object.assign(I18N.de, {
  'Nyx {0} is available': 'Nyx {0} ist verfügbar',
  'Update now': 'Jetzt aktualisieren',
  'Later': 'Später',
  'Downloading update… {0}': 'Lade Update herunter… {0}',
  'Installing the update, Nyx restarts…': 'Update wird installiert, Nyx startet neu…',
  'The update failed: {0}': 'Das Update ist fehlgeschlagen: {0}',
  'Nyx is up to date': 'Nyx ist auf dem neuesten Stand',
  'Could not check for updates: {0}': 'Update-Suche fehlgeschlagen: {0}',
  'Updates are not available in this build': 'Updates sind in diesem Build nicht verfügbar',
  'Close the running games first, the update restarts Nyx.': 'Beende zuerst die laufenden Spiele, das Update startet Nyx neu.',
  'Launcher updates': 'Launcher-Updates',
  'Installed version': 'Installierte Version',
  'Check for updates': 'Nach Updates suchen',
  'Checking…': 'Suche…',
  'Nyx checks for a new version when it starts.': 'Nyx sucht beim Start nach einer neuen Version.',
  'Installation': 'Installation',
  'Ask me first': 'Vorher fragen',
  'Install automatically': 'Automatisch installieren',
  'Ask me first: a window asks when an update is ready. Install automatically: Nyx installs it as soon as no game is running.':
    'Vorher fragen: Beim Start öffnet sich ein Fenster, sobald ein Update bereit ist. Automatisch: Nyx installiert es, sobald kein Spiel läuft.',
});

(function () {
  const api = () => window.__TAURI__ && window.__TAURI__.updater;
  let busy = false, asking = false, retry = null;

  const mode = () => (S.data.behavior.updates.launcherMode === 'auto' ? 'auto' : 'manual');
  const gamesRunning = () => Object.keys(games).length > 0;

  async function currentVersion() {
    try { return await window.__TAURI__.app.getVersion(); } catch (e) { return '?'; }
  }

  // Manual mode: a modal window that asks the user.
  function askUpdate(u) {
    if (asking || busy) return;
    asking = true;
    let d = document.getElementById('updDialog');
    if (!d) { d = el('dialog', { id: 'updDialog' }); document.body.append(d); }
    d.onclose = () => { asking = false; };
    d.replaceChildren(el('div', { className: 'dbody' },
      el('h3', { textContent: t('Nyx {0} is available', [u.version]) }),
      ...(u.body ? [el('div', { className: 'note', textContent: String(u.body).slice(0, 400) })] : []),
      ...(gamesRunning() ? [el('div', { className: 'note', textContent: t('Close the running games first, the update restarts Nyx.') })] : []),
      el('div', { className: 'o-icon-btns', style: 'justify-content:flex-end' },
        el('button', { textContent: t('Later'), onclick: () => d.close() }),
        el('button', { className: 'primary', textContent: t('Update now'), onclick: () => { d.close(); install(u); } }))));
    d.showModal();
  }

  async function install(u) {
    if (busy) return;
    if (gamesRunning()) { toast(t('Close the running games first, the update restarts Nyx.'), true); return; }
    busy = true;
    let total = 0, done = 0;
    setStatus(t('Downloading update… {0}', ['0%']));
    try {
      await u.downloadAndInstall((ev) => {
        if (ev.event === 'Started') total = ev.data.contentLength || 0;
        else if (ev.event === 'Progress') {
          done += ev.data.chunkLength;
          setStatus(t('Downloading update… {0}', [total ? Math.min(100, Math.round(done * 100 / total)) + '%' : '']));
        } else if (ev.event === 'Finished') setStatus(t('Installing the update, Nyx restarts…'));
      });
      setStatus(t('Installing the update, Nyx restarts…'));
    } catch (e) {
      busy = false;
      setStatus(t('The update failed: {0}', [String(e)]), true);
    }
  }

  // silent: on start, no message when there is nothing new or the check fails (for example offline)
  async function check({ silent }) {
    if (!api()) { if (!silent) toast(t('Updates are not available in this build'), true); return null; }
    if (busy || asking) return null;
    let u;
    try { u = await api().check(); } catch (e) {
      if (!silent) toast(t('Could not check for updates: {0}', [String(e)]), true);
      return null;
    }
    if (!u) { if (!silent) toast(t('Nyx is up to date')); return null; }
    if (mode() === 'manual') { askUpdate(u); return u; }
    if (gamesRunning()) {
      // automatic mode: a game is running, try again in 5 minutes
      clearTimeout(retry);
      retry = setTimeout(() => check({ silent: true }), 5 * 60 * 1000);
      return u;
    }
    await install(u);
    return u;
  }

  // The panel sits in Settings > General, right above the Save button.
  function installPanel() {
    const save = document.getElementById('gSave');
    if (!save || document.getElementById('launcherUpd')) return;
    const ver = el('span', { textContent: '…' });
    currentVersion().then((v) => { ver.textContent = v; });
    const btn = el('button', { className: 'm-btn', textContent: t('Check for updates') });
    btn.onclick = async () => {
      btn.disabled = true; btn.textContent = t('Checking…');
      await check({ silent: false });
      btn.disabled = false; btn.textContent = t('Check for updates');
    };
    const p = panel('Launcher updates',
      ctl('Installed version', ver, t('Nyx checks for a new version when it starts.')),
      selCtl('Installation', 'behavior.updates.launcherMode',
        [['manual', t('Ask me first')], ['auto', t('Install automatically')]], null,
        t('Ask me first: a window asks when an update is ready. Install automatically: Nyx installs it as soon as no game is running.')),
      ctl('', btn));
    p.id = 'launcherUpd';
    save.before(p);
  }

  installPanel();
  setTimeout(() => check({ silent: true }), 6000);
  setInterval(() => check({ silent: true }), 6 * 60 * 60 * 1000);
})();
