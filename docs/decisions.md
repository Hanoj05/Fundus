# Decisions

Short notes on why things are built the way they are. Newest first.

## 2026-12-26 – New versions come with one click
- Updating took a terminal and minutes of building, and Fundus never said that there was something new. Hanoj05 wants it to be
  easier for everyone, and nobody has to build Fundus any more to install it.
- Fundus asks GitHub once a day and shows a new version in the sidebar. A click downloads it, compares the checksum and
  starts the new program invisibly as a trial. Only then it takes the place of the old one, and Fundus opens again with the
  same tabs. The old program stays next to it for the way back.
- **Nothing is forced**, that matters to Hanoj05: Without a click nothing is downloaded or restarted, a hidden notice only
  comes back with the next version, and the search can be turned off.
- Hanoj05 chose this over packages for every system ([idea i25](ideas.md)) and over one big file with all libraries
  (AppImage). Every package source needs someone to look after it, and on Bazzite updates would only arrive after a restart
  of the computer. The big file would mean about 35 MB per update instead of 1 MB, and trouble with network drives and
  thumbnails.
- One program is enough for all systems. It is built on Debian 13, which has the oldest libraries of them.
- Fundus sends its own short request. Through GIO, the language of the user would go to GitHub every time.
- The new program continues in the same process. If the desktop started Fundus as a service, it would end a second process
  together with the first one.
- GitHub publishes whatever version number in `Cargo.toml` is not out yet, but only after the program was installed,
  updated and removed on all five systems. So a failed attempt only needs a fix and another push.
- What is finished and tested here is installed on Hanoj05's computer right away. The open Fundus keeps running and offers
  the restart.
- Catch: Only for x86-64. An update is as trustworthy as the account on GitHub it comes from. If one of the libraries
  changes incompatibly in newer systems, one program is no longer enough. The older versions out there need
  `fundus/install.sh` in the archive and `fundus --probe`, so both have to stay.
- Undo: For yourself, turn off the search in the settings. For everyone, revert the commit "Update with one click". The
  versions that are already out keep looking for new ones.

## 2026-12-26 – Everyone can see that Fundus is made by AI
- Hanoj05 wants it to be clear that Claude made Fundus. People trust a file manager with their files, so they should know
  this before they install it.
- The notice is at the top of the README, in the description on GitHub and in "Info zu Fundus" in the app. Releases and
  packages get it, too.
- Undo: Remove it in these places.

## 2026-12-26 – Runs on Arch, Ubuntu, Debian and openSUSE, too
- Hanoj05 wants others to be able to use Fundus on any system. Until now it could only be built on Fedora, and
  `./install.sh --standard` only worked on GNOME and KDE.
- On Fedora, `bauen.sh` still builds in the container, because systems like Bazzite have no Rust. Everywhere else it uses
  the Rust of the system, so that the finished program matches the libraries there.
- `install.sh` no longer knows any file manager by name. It asks the system for the current one, notes it in the service
  file for "Show in folder" and puts it back with `--zurueck`.
- Installing alone changes no defaults. On desktops without fixed ones, like Hyprland, a new app would otherwise take over
  folders right away.
- GTK 4.18 and libadwaita 1.7 are enough now, because Debian 13 has nothing newer. For that, the dialog with the keyboard
  shortcuts is made of the same parts as the settings.
- Checked in containers with all four systems: building, both kinds of tests, installing, replacing and going back. Not
  yet on real computers.
- Catch: Ubuntu 24.04 and everything based on it stays too old, its GTK does not understand the colors in
  `src/style.css`.
- Undo: Take `bauen.sh` and `install.sh` from commit `c0ef8da`.

## 2026-12-26 – Texts on GitHub are in English
- So that others can read them: README, docs, commit messages and what the scripts print. Fundus is also no longer called
  a file manager "for GNOME", that was left over from the time before KDE.
- The app itself, the comments in its code and the names of scripts and switches stay German.
- Undo: The German texts are in commit `c0ef8da`.

## 2026-12-26 – Fundus is public
- So that others can use it. Before that, the whole history was searched for keys, addresses and private paths. Bugs can
  be reported on GitHub under "Issues".
- Catch: Every push is visible to everyone right away, `docs/` included. Private notes no longer belong here.
- Undo: Set it back to private in the settings on GitHub. Copies people already made remain.

## 2026-12-25 – License GPL-3.0
- Anyone may use and change Fundus, but has to pass on changed versions with their source code. The finished program uses
  Poppler, which is under the GPL itself. With the MIT license only the source code of Fundus would be freer, the finished
  program would still fall under the GPL.
- Exactly version 3 (`GPL-3.0-only`): "or later" can be added at any time, but not taken back.
- Undo: As long as all of the code is Hanoj05's, the license can be changed. What has been passed on stays under the GPL.

## 2026-12-25 – Fundus runs on KDE Plasma, too
- Once it is shared, Fundus also reaches people with KDE. There, `./install.sh --standard` would have stopped halfway and
  left the system half switched. Now it recognizes KDE and replaces Dolphin. On other desktops it refuses beforehand.
- The icons come from Adwaita there instead of Breeze, which lacks some of them. "Terminal hier öffnen" (open terminal
  here) now knows Konsole.
- Checked in a container with Plasma 6.8: installer, opening folders, "Show in folder", open dialog, terminal, trash,
  thumbnails. Not yet on a real computer.
- Catch: KDE needs nine more packages, they are listed in the README. Cutting and pasting between Fundus and Dolphin only
  copies.
- Undo: `git revert 82177d6`

## 2026-12-25 – Fundus is on GitHub, private at first
- Hanoj05 wants to share Fundus with others. Before it can go public, it still needs a license, a README for others and a
  new picture, see the [roadmap](roadmap.md).
- The commits carry the anonymous GitHub address instead of the private one, which would otherwise be visible to everyone
  later. It is set for this project only (`git config user.email`).
- Catch: What is uploaded once stays in the history. After going public, others see old versions, too.
- Undo: Delete the repo on GitHub and run `git remote remove origin` here.

## 2026-12-25 – Sidebar with names, as drawers or as a list
- Even tidied up, the narrow rail stayed confusing. Now the name is next to the icon, sorted into pinned, folders, drives
  and servers.
- Out of three drafts, Hanoj05 wanted two to switch between: drawers with tabs and fill levels (default) or a simple list.
  The switch is in the main menu and in the settings.
- "Angeheftet" (pinned) only appears when something is pinned. Behind it are the bookmarks, shared with GNOME Files.
- "Server hinzufügen" (add server) remembers the server. Addresses that contain a password are not saved.
- If a drive from `/etc/fstab` is not mounted, it says "nicht da" (not there) behind it.
- Undo: Take `src/sidebar.rs`, `src/style.css` and `src/window.rs` from commit `9d6529d`.

## 2026-12-25 – Interface tests without the graphics card
- While the Unreal Editor was running, the same checks failed every now and then, with old code as well. Now the processor
  draws the test windows. That takes just as long and does not get in the way.
- Undo: Remove the three variables `LIBGL_ALWAYS_SOFTWARE`, `__EGL_VENDOR_LIBRARY_FILENAMES` and `GSK_RENDERER` from
  `pruefen.sh`.

## 2026-12-25 – Click into the path
- Hanoj05 wanted to change the path with the mouse. A click on the open folder or next to it turns the path into a text
  field, before that only Ctrl+L did. The folder options are now on the arrow behind it.
- Undo: Take `src/pathbar.rs` from commit `9d6529d`.

## 2026-12-25 – Own open and save dialogs
- They run as a separate process. A crash or an update of one does not disturb the other.
- This process does not ask the portal for settings: the portal waits for it while starting, so both would hang.
- It does not save settings. Notes are read again before every change, so none get lost.
- Undo: `./install.sh --zurueck`, or only for this delete `~/.config/xdg-desktop-portal/gnome-portals.conf` and log in
  again.

## 2026-12-25 – Logo: cat in a cardboard folder
- Drawn by GPT-6.3 Astra, Hanoj05 chose it from eight drafts. It stands out and matches the cardboard folders.
- Undo: Take `data/icons` from the first commit and run `./install.sh`.

## 2026-12-25 – Archives, scripts and network drives
- Fundus uses the scripts from the folder of GNOME Files (`~/.local/share/nautilus/scripts`) instead of asking for its
  own. This way "Send to Claude" and "Open in Claude Code" stay up to date even when Claude changes them.
- Opening an archive extracts it next to itself, as in GNOME Files.
- Samba does not report changes. That is why Fundus reads such folders again after each of its own operations.
- Undo: Give archives to another app with "Öffnen mit …" (open with). The rest is in `src/util.rs`, `src/window.rs` and
  `src/folder.rs`.

## 2026-12-25 – Fundus replaces GNOME Files
- `./install.sh --standard` switches folders, "Show in folder" and the dock. It is a switch of its own, so that a plain
  `./install.sh` only updates and changes nothing about the system.
- GNOME Files stays installed as the way back.
- Catch: While it is running, Fundus takes over "Show in folder" even without the switch.
- Undo: `./install.sh --zurueck`

## 2026-12-24 – Projekttool removed again
- Hanoj05 no longer uses it. README, ideas, roadmap and decisions stay, they are useful without the tool as well.
- Undo: Copy `.projekttool` and the commands `projekt-init` and `projekt-update` back in from the Projekttool repo.

## 2026-12-24 – Every tab is a folder tab, the path no longer is
- Before, the parts of the path looked like tabs, while the real tabs were in a bar that looked out of place. Now whatever
  looks like a tab is one.
- Catch: The bar is built from scratch (`src/tabstrip.rs`), because the one from libadwaita cannot be colored per tab.
- Undo: Use `adw::TabBar` in `src/window.rs`, as it briefly was on the same day.

## 2026-12-24 – "Ablage" is now called "Fundus"
- "Ablage" (filing) sounded like an office. A Fundus is a stock of things in which you find something.
- Renamed: the program, the command, the app ID (`de.aislop.Fundus`), folders and the places of the settings.
- Catch: Settings of the Python version are no longer shared.
- Undo: Replace "Fundus" with "Ablage" everywhere, also in the file names in `data/`, and build again.

## 2026-12-24 – A project of its own instead of a subfolder of "ai slop"
- Ablage (today Fundus) is meant to replace GNOME Files in the long run and will be maintained.
- The Python version stays in "ai slop" and is not developed any further.
- Undo: Move the folder back there and add it to the `CLAUDE.md` there.

## 2026-12-24 – Rust instead of Python
- Large folders load more than twice as fast, startup and memory use are a little better.
- Catch: Changes have to be built first, which takes Podman.
- Undo: `./install.sh` in the folder of the Python version. Since the renaming it has settings of its own.

## 2026-12-24 – Projekttool introduced
- Same structure as in the other projects (README, CLAUDE.md, ideas, roadmap, decisions), so that Hanoj05 and Claude find
  their way right away and the Projekttool reader shows everything.
- Undo: Delete the files, remove `.projekttool` and `.claude/commands/projekt-*.md`.
