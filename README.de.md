
**README.de.md (Deutsch)**

````markdown
# Nyx

Ein Desktop-Launcher für Minecraft unter Windows und Linux, gebaut mit Tauri 2 und Rust.

[English](README.md) | **Deutsch**

> Nyx ist in Entwicklung. Funktionen können sich ändern, und einige Teile sind noch in Arbeit.

## Funktionen

- **Instanzen:** Instanzen für jede Minecraft-Version anlegen, duplizieren und als Favorit markieren. Unterstützt werden Fabric, Quilt, Forge und NeoForge.
- **Inhalte von Modrinth:** Mods, Ressourcenpakete, Shader und Datapacks suchen und installieren. Filter nach Kategorie, Loader, Umgebung, Spielversion und Open Source, sortiert nach Relevanz, Downloads, Follows oder Datum.
- **Modpacks:** Modpacks von Modrinth installieren, `.mrpack`-Dateien importieren und exportieren und nach Updates suchen.
- **Server:** Minecraft-Server mit Mods und Plugins verwalten, inklusive Backups und Konsole.
- **Konten:** Anmeldung mit einem Microsoft-Konto.
- **Skins und Capes:** Skin und Cape direkt im Launcher verwalten.
- **Updates:** Der Launcher prüft auf signierte Updates.
- **Sprachen:** Englisch und Deutsch.

Geplant: CurseForge-Unterstützung für Mods, Ressourcenpakete und Shader.

## Installation

Die neueste Version gibt es auf [nyx-launcher.at](https://nyx-launcher.at).

- **Windows:** Den `.exe`-Installer oder die `.msi` ausführen.
- **Linux:** Die `.AppImage` ausführbar machen (`chmod +x Nyx_*.AppImage`) und starten.

## Aus dem Quellcode bauen

Voraussetzungen:

- [Rust](https://rustup.rs) (stable)
- Node.js wird nicht benötigt. Das Frontend ist reines HTML, CSS und JavaScript.
- Tauri CLI: `cargo install tauri-cli --version "^2"`
- Linux (Arch): `sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator-gtk3 librsvg xdotool`

Bauen:

```bash
git clone https://github.com/crqzycat/Nyx.git
cd Nyx/app
cargo tauri build
```

Installer bzw. AppImage liegen danach in `target/release/bundle/`.

Zum Entwickeln startest du `cargo tauri dev` im Ordner `app/`.

## Aufbau des Repos

- `app/`: Die Tauri-Anwendung. `src/` enthält das Rust-Backend mit den Befehlen, `ui/` das Frontend.
- `core/`: `nyx-core`, die gemeinsame Bibliothek für Instanzen, Mod-Installation und Spielstart.
- `Web-Nyx/`: Die Webseite.
- `tools/`: Hilfsskripte für Releases.

## Mitmachen

Issues und Pull Requests sind willkommen. Bei größeren Änderungen bitte vorher ein Issue öffnen, damit wir den Ansatz besprechen können.

## Lizenz

Nyx steht unter der GNU General Public License v3.0. Siehe [LICENSE](LICENSE).

Nyx ist nicht mit Mojang, Microsoft oder CurseForge verbunden. Minecraft ist eine Marke von Mojang Studios.
````

Zwei Dinge sollten vor dem Veröffentlichen geklärt werden:

- **Widerspruch zum CurseForge-Formular:** Dort steht „free, closed-source“, während das Repo jetzt öffentlich und unter GPL-3.0 ist. Passe den Satz im Formular an (z. B. „source available under GPL-3.0, planned to be open source“), bevor du es abschickst, sonst passen Formular und Repo nicht zusammen.
- **Build-Anleitung:** Die Arch-Paketliste musst du gegen dein System prüfen, und der Befehl `cargo install tauri-cli` ist nicht getestet. Falls es bei dir abweicht, sag Bescheid und ich passe die Anleitung an.