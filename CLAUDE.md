# Regeln für Claude – Fundus

## Projektdateien

- `README.md` – Überblick und **Aktueller Stand**; bei größeren Änderungen mitpflegen
- `docs/ideen.md` – Ideen mit 💭 / 🤔 / ➡️, nichts ist entschieden
- `docs/roadmap.md` – Aufgaben `- [ ]` / `- [x]`, Erledigtes mit Datum `(TT.MM.JJJJ)`
- `docs/entscheidungen.md` – neueste oben, mit Grund und **Zurück:**

Wird etwas entschieden oder gebaut: Roadmap abhaken, Entscheidung mit Begründung festhalten,
Idee auf ➡️ setzen. Neue Ideen aus dem Gespräch in `docs/ideen.md` eintragen.

## Arbeitsweise

- Sprache: Deutsch, einfache Worte
- Claude baut
- Bauen nur mit `./bauen.sh` (Container), auf dem System ist kein Rust installiert
- Nach Änderungen am Code: Funktionstests und `./pruefen.sh`, bei Änderungen am Aussehen die Bilder in
  `target/bilder` ansehen
- Git: nur auf Jonahs Wunsch committen und pushen

## Aussehen

- Darf nicht wie GNOME Dateien aussehen, kein Lila
- Farbe tragen nur Dateien, Ordner und Auswahl

## Tabus

- App-Kennung `de.aislop.Fundus` nicht ändern: daran hängen App-Eintrag und Standardprogramm
- Tests nie mit den echten Einstellungen oder dem echten Papierkorb der Oberfläche laufen lassen, dafür gibt es
  `./pruefen.sh`
- Keine Geheimnisse in `.md`-Dateien
