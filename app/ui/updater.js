// Launcher self-update. Asks https://nyx-launcher.at/latest.json (see tauri.conf.json > plugins > updater),
// shows a banner when a newer version exists and installs it from inside the launcher.
// Needs the Tauri updater plugin. Loaded after i18n.de.js and before boot.js.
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
});

(function () {
  const api = () => window.__TAURI__ && window.__TAURI__.updater;
  let busy = false, banner = null;

  async function currentVersion() {
    try { return await window.__TAURI__.app.getVersion(); } catch (e) { return '?'; }
  }

  function drawBanner(u, text, actions) {
    if (!banner) {
      banner = el('div', { id: 'updBanner' });
      Object.assign(banner.style, {
        position: 'fixed', right: '18px', bottom: '18px', zIndex: 60, maxWidth: '360px', padding: '14px 16px',
        background: 'var(--panel)', border: '1px solid var(--accent)', borderRadius: '14px',
        boxShadow: '0 8px 28px rgba(0,0,0,.45)', display: 'flex', flexDirection: 'column', gap: '10px',
      });
      document.body.append(banner);
    }
    banner.replaceChildren(el('strong', { textContent: text }),
      ...(u && u.body ? [el('div', { className: 'note', textContent: String(u.body).slice(0, 300) })] : []),
      el('div', { style: 'display:flex;gap:8px;justify-content:flex-end' }, ...actions));
  }

  function offer(u) {
    drawBanner(u, t('Nyx {0} is available', [u.version]), [
      el('button', { textContent: 'Later', onclick: () => { banner.remove(); banner = null; } }),
      el('button', { className: 'primary', textContent: 'Update now', onclick: () => install(u) }),
    ]);
  }

  async function install(u) {
    if (busy) return;
    if (Object.keys(games).length) { toast(t('Close the running games first, the update restarts Nyx.'), true); return; }
    busy = true;
    let total = 0, done = 0;
    drawBanner(null, t('Downloading update… {0}', ['0%']), []);
    try {
      await u.downloadAndInstall((ev) => {
        if (ev.event === 'Started') total = ev.data.contentLength || 0;
        else if (ev.event === 'Progress') {
          done += ev.data.chunkLength;
          drawBanner(null, t('Downloading update… {0}', [total ? Math.min(100, Math.round(done * 100 / total)) + '%' : '']), []);
        } else if (ev.event === 'Finished') drawBanner(null, t('Installing the update, Nyx restarts…'), []);
      });
      drawBanner(null, t('Installing the update, Nyx restarts…'), []);
    } catch (e) {
      busy = false;
      toast(t('The update failed: {0}', [String(e)]), true);
      offer(u);
    }
  }

  // silent: on start, no message when there is nothing new or the check fails (for example offline)
  async function check({ silent }) {
    if (!api()) { if (!silent) toast(t('Updates are not available in this build'), true); return null; }
    if (busy) return null;
    try {
      const u = await api().check();
      if (u) offer(u);
      else if (!silent) toast(t('Nyx is up to date'));
      return u;
    } catch (e) {
      if (!silent) toast(t('Could not check for updates: {0}', [String(e)]), true);
      return null;
    }
  }

  // A panel at the end of Settings > Behavior, added without touching settingsui.js.
  if (typeof buildBehavior === 'function') {
    const original = buildBehavior;
    buildBehavior = function (box) {
      original(box);
      const ver = el('span', { textContent: '…' });
      currentVersion().then((v) => { ver.textContent = v; });
      const btn = el('button', { className: 'm-btn', textContent: 'Check for updates' });
      btn.onclick = async () => {
        btn.disabled = true; btn.textContent = tr('Checking…');
        await check({ silent: false });
        btn.disabled = false; btn.textContent = tr('Check for updates');
      };
      box.append(panel('Launcher updates', ctl('Installed version', ver, 'Nyx checks for a new version when it starts.'), ctl('', btn)));
    };
  }

  setTimeout(() => check({ silent: true }), 6000);
  setInterval(() => { if (!banner) check({ silent: true }); }, 6 * 60 * 60 * 1000);
})();
