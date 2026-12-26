# Rules for Claude – Fundus

## Project files

- `README.md` – overview and **Current status**; keep it up to date after larger changes
- `docs/ideas.md` – ideas with 💭 / 🤔 / ➡️, nothing is decided
- `docs/roadmap.md` – tasks `- [ ]` / `- [x]`, finished ones with date `(DD.MM.YYYY)`
- `docs/decisions.md` – newest first, with the reason and **Undo:**

When something is decided or built: tick it off in the roadmap, record the decision with its reason, set the idea to ➡️.
Add new ideas from the conversation to `docs/ideas.md`.

## How to work

- Language: talk to Jonah in German, simple words. Everything others read is in English: `.md` files, commit messages, the
  repo description, the output of the scripts. The app itself and the comments in `src/` are German
- Claude builds
- Build only with `./bauen.sh`. On Jonah's system it uses a container, there is no Rust installed
- After changes to the code: function tests and `./pruefen.sh`; after changes to the look, view the pictures in
  `target/bilder`
- When something is finished and tested, install it on Jonah's computer with `./install.sh`. An open Fundus keeps running
  and offers the restart itself, never close it
- Git: commit and push only when Jonah asks for it. `./veroeffentlichen.sh <version>` sends a new version to everyone, so
  also only when Jonah asks for it

## Look

- Must not look like GNOME Files, no purple
- Only files, folders and the selection carry color

## Off limits

- Do not change the app ID `de.aislop.Fundus`: the app entry and the default file manager depend on it
- Keep `fundus --probe` and `fundus/install.sh` in the archive working: the versions out there update with them
- Never run the interface tests with the real settings or the real trash, that is what `./pruefen.sh` is for
- No secrets in `.md` files
