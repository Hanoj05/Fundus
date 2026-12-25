# Entscheidungen

Kurze Notizen, warum etwas so gebaut ist. Neueste oben.

## 2026-12-26 – Fundus ist öffentlich
- Damit andere es nutzen können. Vorher ist die ganze Historie nach Schlüsseln, Adressen und privaten Pfaden durchsucht
  worden. Fehler lassen sich auf GitHub unter „Issues“ melden.
- Haken: Jeder Push ist sofort für alle sichtbar, auch `docs/`. Private Notizen gehören nicht mehr hierher.
- Zurück: Auf GitHub in den Einstellungen wieder auf privat stellen. Schon gezogene Kopien bleiben.

## 2026-12-25 – Lizenz GPL-3.0
- Jeder darf Fundus nutzen und ändern, muss geänderte Fassungen aber mit Quellcode weitergeben. Das fertige Programm nutzt
  Poppler, das selbst unter der GPL steht.
- Genau Version 3 (`GPL-3.0-only`): „oder später“ lässt sich jederzeit ergänzen, aber nicht zurücknehmen.
- Zurück: Solange aller Code von Hanoj05 ist, kann er die Lizenz wechseln. Schon Weitergegebenes bleibt unter der GPL.

## 2026-12-25 – Fundus läuft auch unter KDE Plasma
- Beim Teilen landet Fundus auch bei Leuten mit KDE. `./install.sh --standard` wäre dort mittendrin abgebrochen und hätte
  das System halb umgestellt. Jetzt erkennt es KDE und ersetzt Dolphin, auf anderen Oberflächen lehnt es vorher ab.
- Die Symbole kommen dort von Adwaita statt von Breeze, dem fehlen einige. „Terminal hier öffnen“ kennt jetzt Konsole.
- Geprüft in einem Container mit Plasma 6.8: Installer, Ordner öffnen, „Im Ordner anzeigen“, Fenster zum Öffnen,
  Terminal, Papierkorb, Vorschaubilder. Noch nicht auf einem echten Rechner.
- Haken: Unter KDE müssen neun Pakete dazu, sie stehen in der README. Ausschneiden zwischen Fundus und Dolphin kopiert nur.
- Zurück: Diesen Commit mit `git revert` rückgängig machen.

## 2026-12-25 – Fundus liegt auf GitHub, erst privat
- Hanoj05 möchte Fundus mit anderen teilen. Für öffentlich fehlen noch Lizenz, README für andere und ein neues Bild, siehe
  [Roadmap](roadmap.md).
- In den Commits steht die anonyme GitHub-Adresse statt der privaten, sonst wäre die später für alle sichtbar. Für dieses
  Projekt ist sie fest eingestellt (`git config user.email`).
- Haken: Was einmal hochgeladen ist, bleibt in der Historie. Nach dem Umstellen sehen andere auch alte Fassungen.
- Zurück: Repo auf GitHub löschen, hier `git remote remove origin`.

## 2026-12-25 – Seitenleiste mit Namen, als Fächer oder als Liste
- Die schmale Schiene blieb auch aufgeräumt unübersichtlich. Jetzt steht der Name neben dem Symbol, sortiert nach
  Angeheftet, Ordner, Laufwerke und Server.
- Hanoj05 wollte aus drei Entwürfen zwei zum Umschalten: Fächer mit Reitern und Füllstand (Standard) oder eine einfache
  Liste. Der Schalter steht im Hauptmenü und in den Einstellungen.
- „Angeheftet“ erscheint nur, wenn etwas angeheftet ist. Dahinter stecken die Lesezeichen, gemeinsam mit GNOME Dateien.
- „Server hinzufügen“ merkt sich den Server. Adressen mit Passwort darin werden nicht gespeichert.
- Hängt ein Laufwerk aus `/etc/fstab` nicht, steht „nicht da“ dahinter.
- Zurück: `src/sidebar.rs`, `src/style.css` und `src/window.rs` aus Commit `9d6529d` holen.

## 2026-12-25 – Oberflächentests ohne Grafikkarte
- Lief nebenbei der Unreal Editor, scheiterten dieselben Prüfungen mal so, mal so, auch mit altem Code. Jetzt rechnet
  der Prozessor die Testfenster, das dauert gleich lang und stört nebenbei nicht.
- Zurück: in `pruefen.sh` die drei Variablen `LIBGL_ALWAYS_SOFTWARE`, `__EGL_VENDOR_LIBRARY_FILENAMES` und
  `GSK_RENDERER` entfernen.

## 2026-12-25 – Pfad zum Hineinklicken
- Hanoj05 wollte den Pfad mit der Maus ändern können. Klick auf den offenen Ordner oder daneben macht daraus ein
  Eingabefeld, vorher ging das nur mit Strg+L. Die Ordneroptionen liegen jetzt auf dem Pfeil dahinter.
- Zurück: `src/pathbar.rs` aus Commit `9d6529d` holen.

## 2026-12-25 – Eigene Fenster zum Öffnen und Speichern
- Sie laufen als eigener Prozess. Ein Absturz oder ein Update des einen stört den anderen nicht.
- Dieser Prozess fragt das Portal nicht nach Einstellungen: Es wartet beim Start selbst auf ihn, beide stünden still.
- Er speichert keine Einstellungen. Notizen werden vor jeder Änderung neu gelesen, damit keine verloren gehen.
- Zurück: `./install.sh --zurueck`, oder nur dafür `~/.config/xdg-desktop-portal/gnome-portals.conf` löschen und neu
  anmelden.

## 2026-12-25 – Logo: Katze in der Pappmappe
- Von GPT-6.3 Astra gezeichnet, Hanoj05 hat aus acht Entwürfen gewählt. Fällt auf und passt zu den Papp-Ordnern.
- Zurück: `data/icons` aus dem ersten Commit holen und `./install.sh`.

## 2026-12-25 – Archive, Skripte und Netzlaufwerke
- Fundus nutzt die Skripte aus dem Ordner von GNOME Dateien (`~/.local/share/nautilus/scripts`) mit, statt eigene zu
  verlangen. So bleiben „Send to Claude“ und „Open in Claude Code“ auch dann aktuell, wenn Claude sie ändert.
- Archive werden beim Öffnen neben sich entpackt, wie in GNOME Dateien.
- Samba meldet keine Änderungen. Fundus liest solche Ordner deshalb nach jedem eigenen Vorgang neu ein.
- Zurück: Archive über „Öffnen mit …“ einer anderen App geben; der Rest steckt in `src/util.rs`, `src/window.rs` und
  `src/folder.rs`.

## 2026-12-25 – Fundus ersetzt GNOME Dateien
- `./install.sh --standard` stellt Ordner, „Im Ordner anzeigen“ und das Dock um. Ein eigener Schalter, damit ein
  einfaches `./install.sh` nur aktualisiert und nichts am System umstellt.
- GNOME Dateien bleibt installiert, als Weg zurück.
- Haken: Fundus übernimmt „Im Ordner anzeigen“ auch ohne den Schalter, solange es läuft.
- Zurück: `./install.sh --zurueck`

## 2026-12-24 – Projekttool wieder entfernt
- Hanoj05 nutzt es nicht mehr. README, Ideen, Roadmap und Entscheidungen bleiben, sie sind auch ohne das Werkzeug nützlich.
- Zurück: `.projekttool` und die Befehle `projekt-init` und `projekt-update` aus dem Projekttool-Repo wieder hineinkopieren.

## 2026-12-24 – Jeder Tab ist ein Ordnerreiter, der Pfad nicht mehr
- Vorher sahen die Teile des Pfads wie Tabs aus, die echten Tabs lagen in einer fremd wirkenden Leiste. Jetzt ist, was
  wie ein Tab aussieht, auch einer.
- Haken: Die Leiste ist selbst gebaut (`src/tabstrip.rs`), weil sich die von libadwaita nicht je Tab färben lässt.
- Zurück: `adw::TabBar` in `src/window.rs` einsetzen, wie es am selben Tag kurz war.

## 2026-12-24 – „Ablage“ heißt jetzt „Fundus“
- „Ablage“ klang nach Büro. Fundus ist ein Vorrat, in dem man etwas findet.
- Umbenannt sind Programm, Befehl, App-Kennung (`de.aislop.Fundus`), Ordner und die Orte der Einstellungen.
- Haken: Einstellungen der Python-Fassung werden nicht mehr mitbenutzt.
- Zurück: überall „Fundus“ durch „Ablage“ ersetzen, auch bei Dateinamen in `data/`, und neu bauen.

## 2026-12-24 – Eigenes Projekt statt Unterordner von „ai slop“
- Ablage (heute Fundus) soll langfristig GNOME Dateien ersetzen und wird weiter gepflegt.
- Die Python-Fassung bleibt in „ai slop“, sie wird nicht weiterentwickelt.
- Zurück: Ordner wieder dorthin verschieben und in der dortigen `CLAUDE.md` eintragen.

## 2026-12-24 – Rust statt Python
- Große Ordner laden mehr als doppelt so schnell, Start und Speicherbedarf sind etwas besser.
- Haken: Änderungen müssen erst gebaut werden, dafür braucht es Podman.
- Zurück: `./install.sh` im Ordner der Python-Fassung. Seit der Umbenennung hat sie eigene Einstellungen.

## 2026-12-24 – Projekttool eingeführt
- Gleiche Struktur wie in den anderen Projekten (README, CLAUDE.md, Ideen, Roadmap, Entscheidungen),
  damit Hanoj05 und Claude sich sofort zurechtfinden und der Projekttool-Reader alles anzeigt.
- Zurück: Dateien löschen, `.projekttool` und `.claude/commands/projekt-*.md` entfernen.
