# Fundus

Dateiexplorer für GNOME, geschrieben in Rust mit GTK 4 und libadwaita. Oberfläche auf Deutsch, eigenes Aussehen und
ein paar Funktionen, die andere Explorer nicht haben.

Ziel: langfristig GNOME Dateien im Alltag ersetzen.

## Aktueller Stand (Kurzfassung)

| Bereich | Stand |
|---|---|
| Funktionen | vollständig, siehe [Besonderheiten](#besonderheiten) und [Außerdem](#außerdem) |
| Tests | Funktionstests und Oberflächentest, siehe [Tests](#tests) |
| Ersatz für GNOME Dateien | umgestellt mit `./install.sh --standard`; offen: Test mit echten Geräten, siehe [Roadmap](docs/roadmap.md) |

![Ein Ordner in Fundus](Vorschau.png)

## Starten

```sh
./bauen.sh                          # bauen, Ergebnis: target/release/fundus
./target/release/fundus ~/Downloads # direkt starten
./install.sh                        # bauen und für den aktuellen Benutzer installieren (ohne root), auch für Updates
./install.sh --standard             # dasselbe, und Fundus ersetzt GNOME Dateien
./install.sh --zurueck              # GNOME Dateien ist wieder Standard, Fundus bleibt installiert
./install.sh --entfernen            # zurückstellen und Fundus entfernen
```

Gebaut wird in einem Podman-Container, auf dem System muss kein Rust installiert sein. Beim ersten Mal legt `bauen.sh`
dafür das Image `fundus-bau:<Fedora-Version>` und das Volume `fundus-cargo` an. Wieder loswerden:
`podman rmi fundus-bau:45; podman volume rm fundus-cargo`.

Das Programm nutzt die GNOME-Bibliotheken des Systems. Es braucht GTK ≥ 4.20 und libadwaita ≥ 1.8; auf Bazzite und
Fedora Silverblue ist alles schon dabei.

## Aktualisieren

Nach Änderungen am Code `./install.sh` ausführen, dann alle Fundus-Fenster schließen und neu öffnen. Einstellungen,
Notizen und die Wahl als Standard bleiben erhalten. Auch nach einem Wechsel auf eine neue Fedora-Hauptversion einmal
`./install.sh` ausführen, das Image dafür entsteht von selbst.

## GNOME Dateien ersetzen

`./install.sh --standard` stellt um:

- Ordner öffnen sich in Fundus, Archive entpackt Fundus.
- „Im Ordner anzeigen“ aus anderen Apps landet in Fundus (`org.freedesktop.FileManager1`).
- Die Fenster zum Öffnen und Speichern in anderen Apps kommen von Fundus (XDG-Portal). Sie laufen als eigener Prozess
  `fundus --auswahl`, der sich nach zehn Sekunden ohne Fenster beendet.
- Im Dock steht Fundus an der Stelle von GNOME Dateien.

## Aufbau

Jeder offene Tab ist ein Ordnerreiter oben, in der Farbe seines Ordners. Neue Tabs gibt es mit Mittelklick auf einen
Ordner oder Strg+T. Reiter lassen sich umsortieren, in ein anderes Fenster ziehen oder zu einem eigenen Fenster
herausziehen; Mittelklick schließt sie. Darunter steht der Pfad: Klick auf einen Teil öffnet ihn, Klick auf den
letzten oder daneben macht daraus ein Eingabefeld (auch Strg+L). Der Pfeil dahinter zeigt die Ordneroptionen. Links
liegt die Seitenleiste (F9) mit Angeheftetem, Ordnern, Laufwerken und Servern, wahlweise als Fächer oder Liste
(Hauptmenü oder Einstellungen), rechts die Details (F4). Ordner sind aus Karton oder in der Farbe, die du ihnen gibst.

## Besonderheiten

- **Wiedervorlage** (Rechtsklick): Die Datei liegt am gewählten Tag auf der Übersicht, mit Zähler in der Seitenleiste.
- **Haltbarkeit** (Rechtsklick, nur Dateien): Ab dem gewählten Tag wandert die Datei von selbst in den **Papierkorb**, nie
  endgültig weg. Das passiert nur, während Fundus läuft. Liegt am selben Pfad inzwischen eine andere Datei, wird sie
  verschont. Speichert ein Programm die Datei durch Ersetzen, verfällt deshalb auch die Haltbarkeit.
- **Haftnotiz** (Strg+E): Klebt sichtbar auf Datei oder Ordner und wird von der Suche gefunden.
- **Zeitstrahl** (Strg+J): Zeigt, wann im Ordner gearbeitet wurde. Mit der Maus einen Zeitraum aufziehen filtert.
- **Ordner zeigen ihren Inhalt**: Bilder schauen heraus, leere Ordner sehen leer aus. Farbe per Rechtsklick.

## Außerdem

Tabs, Raster und Liste, Übersicht mit zuletzt benutzten Dateien und Speicherplatz, Schnellvorschau (Leertaste) für Bilder,
Text, PDF, Audio und Video, Suche nach Name, Inhalt, Typ und Datum, Rückgängig und Wiederholen, Konfliktabfrage beim
Kopieren, Stapelumbenennung, Archive (ZIP mit Passwort, TAR.XZ, TAR.GZ, 7Z), Papierkorb, Laufwerke, Netzwerk,
Eigenschaften mit Rechten und Prüfsumme, die Rechtsklick-Skripte aus GNOME Dateien, „Zu Steam hinzufügen“. Lesezeichen und Zwischenablage sind mit GNOME Dateien gemeinsam.
Alle Tastenkürzel: Strg+?

## Alte Fassung

Fundus hieß zuerst „Ablage“ und war in Python geschrieben. Diese Fassung liegt weiter in
`~/Downloads/ai slop/GNOME Dateiexplorer`, hat eigene Einstellungen und wird nicht weiterentwickelt.

## Wo liegt was

| Datei | Aufgabe |
|---|---|
| `src/ops.rs` | Kopieren, Verschieben, Löschen, Archive, Rückgängig. Ohne Oberfläche. |
| `src/marks.rs` | Wiedervorlage, Haltbarkeit, Haftnotizen |
| `src/folder.rs` | Ordnerinhalt, der sich selbst aktuell hält |
| `src/browser.rs` | Dateiansicht eines Tabs, Suche, Ziehen und Ablegen |
| `src/service.rs` | „Im Ordner anzeigen“ aus anderen Apps |
| `src/chooser.rs` | Fenster zum Öffnen und Speichern in anderen Apps |
| `src/window.rs`, `app.rs` | Fenster, Menüs, Aktionen, Vorgänge, Zwischenablage |
| `src/tabstrip.rs`, `pathbar.rs`, `sidebar.rs`, `start.rs`, `details.rs`, `dialogs.rs`, `preview.rs` | Reiter der Tabs, Pfad, Seitenleiste, Übersicht, Details, Dialoge, Schnellvorschau |
| `src/art.rs`, `canvas.rs`, `thumbs.rs`, `timeline.rs`, `style.css` | Aussehen und Vorschaubilder |
| `src/ffi.rs` | Anbindung an GnomeDesktop und GnomeAutoar, für die es keine aktuellen Rust-Pakete gibt |

Gespeichert wird in `~/.config/fundus/einstellungen.json` und `~/.local/share/fundus-merkzettel.json`.
Ordnerfarben liegen in den GNOME-Metadaten.

## Tests

```sh
./bauen.sh test --no-run    # baut die Tests und nennt die Datei; sie muss außerhalb des Containers laufen (Papierkorb)
FUNDUS_TEST_NETZ=smb://name@server/freigabe <Testdatei> --ignored network   # auf einer echten Freigabe
./pruefen.sh                # bedient die Oberfläche mit Maus und Tastatur in unsichtbaren GNOME-Sitzungen
```

## Was zum Ersatz von GNOME Dateien noch fehlt

- Apps, die nicht über das Portal fragen, zeigen weiter ihr eigenes Fenster zum Öffnen und Speichern.
- Läuft GNOME Dateien gerade und Fundus nicht, landet „Im Ordner anzeigen“ in dieser Zeit noch dort.
- GNOME Dateien installiert lassen: Es ist der Weg zurück, falls mit Fundus etwas nicht stimmt.
- USB-Geräte, Handys und „Als Administrator öffnen“ sind eingebaut, aber nicht mit echten Geräten
  getestet.

## Grenzen

- Verschiebt ein anderes Programm eine Datei, bleiben Notiz und Termine am alten Pfad zurück.
- Vorschaubilder gibt es nur für lokale Dateien.
- Auf Samba-Freigaben zeigt Fundus eigene Änderungen sofort, die von anderen Geräten erst nach F5.

## Dokumentation

- [Ideen](docs/ideen.md) – noch nichts entschieden
- [Roadmap](docs/roadmap.md) – konkrete Aufgaben
- [Entscheidungen](docs/entscheidungen.md) – warum etwas so gebaut ist
