# Fundus

A file manager for Linux, written in Rust with GTK 4 and libadwaita. It has its own look and a few features other file
managers don't have. It runs on GNOME, [KDE Plasma](#kde-plasma) and other desktops. The app itself only speaks German.

> [!WARNING]
> **Fundus is made by AI.** Claude, an AI by Anthropic, wrote the code, the tests and these texts. A human decides what
> gets built, but do not assume that a human has checked every line. Fundus moves and deletes files, so keep a backup of
> everything that matters to you.

![A folder in Fundus](Vorschau.png)

## Current status

| Area | Status |
|---|---|
| Features | complete, see [Highlights](#highlights) and [Also included](#also-included) |
| Tests | function tests, interface test and a test of the finished program on all systems, see [Tests](#tests) |
| Updates | one click in Fundus, see [Updating](#updating) |
| Replacing your file manager | done; still open: a test with real devices, see the [roadmap](docs/roadmap.md) |
| Fedora with GNOME | tested on a real computer with Bazzite 45 |
| Arch, Ubuntu 26.04, Debian 13, openSUSE Tumbleweed, KDE Plasma | tested in containers, not yet on real computers |

## Highlights

- **Reminders** (*Wiedervorlage*, right-click): On the day you choose, the file shows up on the overview, with a counter in
  the sidebar.
- **Expiry dates** (*Haltbarkeit*, right-click, files only): From the day you choose, the file moves to the **trash** by
  itself. It is never deleted for good. This only happens while Fundus is running. If there is a different file at the same
  path by then, it is left alone. That is why the date is also lost when a program saves the file by replacing it.
- **Sticky notes** (*Haftnotiz*, Ctrl+E): They stick visibly to a file or folder, and the search finds them.
- **Timeline** (*Zeitstrahl*, Ctrl+J): Shows when work was done in a folder. Drag over a period with the mouse to see only
  the files from that time.
- **Folders show what is inside**: Pictures stick out, empty folders look empty. Right-click to give them a color.

## Also included

Tabs, grid and list view, an overview with recent files and disk space, quick preview (space bar) for pictures, text, PDF,
audio and video, search by name, content, type and date, undo and redo, questions about conflicts while copying, batch
renaming, archives (ZIP with password, TAR.XZ, TAR.GZ, 7Z), trash, drives, network, properties with permissions and
checksum, the right-click scripts from GNOME Files, adding games to Steam (on Bazzite and other systems with
`steamos-add-to-steam`). Bookmarks and clipboard are shared with GNOME Files.
All keyboard shortcuts: Ctrl+?

## Layout

Every open tab is a folder tab at the top, in the color of its folder. A middle-click on a folder or Ctrl+T opens a new
one. Tabs can be reordered, dragged into another window or pulled out into a window of their own, a middle-click closes
them. Below is the path: a click on a part opens it, a click on the last part or next to it turns the path into a text
field (so does Ctrl+L). The arrow behind it shows the folder options. On the left is the sidebar (F9) with pinned items,
folders, drives and servers, as drawers or as a simple list (main menu or settings), on the right are the details (F4).
Folders are made of cardboard or have the color you give them.

## Installing

Fundus is ready-made for 64-bit PCs (x86-64). For other computers, like those with ARM, you can
[build it yourself](#building-it-yourself).

### 1. Get the libraries

Pick your system. Ubuntu 24.04 and everything based on it, like Linux Mint 22, is too old. If you want thumbnails of PDFs
on Arch, Ubuntu, Debian or openSUSE, add `papers` to the list.

#### Fedora and systems based on it, like Bazzite, Silverblue and Kinoite

With GNOME, everything is already there. With KDE and other desktops, a few packages are missing, the last three are for
thumbnails:

```sh
sudo dnf install gtk4 libadwaita gtksourceview5 poppler-glib gnome-desktop4 gnome-autoar gvfs gvfs-smb gvfs-mtp \
    xdg-utils glycin-thumbnailer gst-thumbnailers papers-thumbnailer
```

On systems with a read-only base like Kinoite and Bazzite, use `rpm-ostree install --allow-inactive` instead of
`sudo dnf install` and restart afterwards.

#### Arch and systems based on it

```sh
sudo pacman -S --needed gtk4 libadwaita gtksourceview5 poppler-glib gnome-desktop-4 gnome-autoar gvfs gvfs-smb \
    gvfs-mtp xdg-utils glycin gst-thumbnailers
```

#### Ubuntu 26.04

```sh
sudo apt install curl libgtk-4-1 libadwaita-1-0 libgtksourceview-5-0 libpoppler-glib8t64 libgnome-desktop-4-2t64 \
    libgnome-autoar-0-0 libglib2.0-bin gvfs-backends xdg-utils glycin-thumbnailers gst-video-thumbnailer
```

#### Debian 13

```sh
sudo apt install curl libgtk-4-1 libadwaita-1-0 libgtksourceview-5-0 libpoppler-glib8t64 libgnome-desktop-4-2t64 \
    libgnome-autoar-0-0 libglib2.0-bin gvfs-backends xdg-utils ffmpegthumbnailer
```

#### openSUSE Tumbleweed

```sh
sudo zypper install curl libgtk-4-1 libadwaita-1-0 libgtksourceview-5-0 libpoppler-glib8 libgnome-desktop-4-2 \
    libgnome-autoar-0-0 glib2-tools gvfs gvfs-backends gvfs-backend-samba xdg-utils desktop-file-utils gst-thumbnailers
```

#### Other systems

You need GTK ≥ 4.18, libadwaita ≥ 1.7 and GLib ≥ 2.84, plus GtkSourceView 5, Poppler with GLib, GNOME Desktop 4 and GNOME
Autoar. The installer says which libraries are missing or too old.

### 2. Install Fundus

```sh
curl -L https://github.com/Hanoj05/Fundus/releases/latest/download/fundus-x86_64.tar.gz | tar -xz
fundus/install.sh
```

This installs Fundus for the current user, without root. There are three options:

| Command | What it does |
|---|---|
| `fundus/install.sh --standard` | installs, and Fundus [replaces your file manager](#replacing-your-file-manager) |
| `fundus/install.sh --zurueck` | your old file manager is the default again, Fundus stays installed |
| `fundus/install.sh --entfernen` | the same, and Fundus is removed |

The folder `fundus` can go afterwards. If you need one of the options later, just download it again.

## Updating

Once a day, Fundus looks for a new version and shows it in the sidebar. One click downloads it, checks it, tries it out and
opens Fundus again with the same tabs. Copying and other running operations are finished first. Settings, notes and the
choice of your file manager are kept.

- **Nothing happens without your click.** You can hide the notice until the next version comes out, or turn the search off
  in the settings (*Nach neuen Versionen sehen*).
- **If something goes wrong**, like a broken download or a system that is too old, the version you have keeps running.
- **Going back**: The settings have a button for the version before (*Vorherige Version*). If Fundus does not even open any
  more: `mv ~/.local/bin/.fundus-vorher ~/.local/bin/fundus`
- **Privacy**: The search asks GitHub for the latest version and says nothing about you or your computer. As with every
  website, GitHub sees your IP address.

Install Fundus once more as described above if it is older than version 2.1.0 and does not know this yet, or if it stops
opening after a big system upgrade. If you [built it yourself](#building-it-yourself), the click replaces your program with
the ready-made one. To build the new version instead, run `git pull && ./install.sh`.

## Replacing your file manager

This is what `./install.sh --standard` changes:

- Folders open in Fundus. So do archives, if your old file manager opened them, like GNOME Files does.
- "Show in folder" in other apps opens Fundus (`org.freedesktop.FileManager1`).
- The open and save dialogs in other apps come from Fundus (XDG portal). They run as a separate process,
  `fundus --auswahl`, which quits after ten seconds without a window.
- In the GNOME dock, Fundus takes the place of the old file manager.

Keep your old file manager installed: it is the way back if something is wrong with Fundus.

## KDE Plasma

- KDE apps keep their own open and save dialogs.
- Archives still open in Ark.
- Cutting in Fundus and pasting in Dolphin only copies, the original stays. It is the same the other way round.

## Limitations

- USB devices, phones and "Als Administrator öffnen" (open as administrator) are built in, but not tested with real
  devices.
- Apps that do not ask the portal still show their own open and save dialogs.
- While your old file manager is running and Fundus is not, "Show in folder" still goes there.
- If another program moves a file, its note and dates stay behind at the old path.
- Only local files have thumbnails.
- On Samba shares, Fundus shows its own changes right away, those from other devices only after F5.

## Building it yourself

This takes a few minutes. You need Rust ≥ 1.92, the packages from [Installing](#installing) and these:

| System | Packages |
|---|---|
| Fedora and systems based on it | `git podman` |
| Arch | `git base-devel rust` |
| Ubuntu 26.04 | `git cargo libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libpoppler-glib-dev libgnome-desktop-4-dev libgnome-autoar-0-dev` |
| Debian 13 | `git gcc rustup libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libpoppler-glib-dev libgnome-desktop-4-dev libgnome-autoar-0-dev`, then run `rustup default stable` |
| openSUSE Tumbleweed | `git cargo gtk4-devel libadwaita-devel gtksourceview5-devel libpoppler-glib-devel libgnome-desktop-4-devel gnome-autoar-devel` |

```sh
git clone https://github.com/Hanoj05/Fundus.git
cd Fundus
./install.sh    # builds Fundus and installs it, with the same options as above
```

On Fedora, Fundus is built in a Podman container, so you do not have to install Rust. The first build creates the image
`fundus-bau:<Fedora version>` (about 1.5 GB) and the volume `fundus-cargo`. To get rid of them:
`podman rmi fundus-bau:45; podman volume rm fundus-cargo`.

## Where to find what

| File | Purpose |
|---|---|
| `src/ops.rs` | Copying, moving, deleting, archives, undo. Without any interface. |
| `src/marks.rs` | Reminders, expiry dates, sticky notes |
| `src/folder.rs` | Folder contents that keep themselves up to date |
| `src/browser.rs` | File view of a tab, search, drag and drop |
| `src/service.rs` | "Show in folder" from other apps |
| `src/chooser.rs` | Open and save dialogs in other apps |
| `src/window.rs`, `app.rs` | Windows, menus, actions, running operations, clipboard |
| `src/tabstrip.rs`, `pathbar.rs`, `sidebar.rs`, `start.rs`, `details.rs`, `dialogs.rs`, `preview.rs` | Tabs, path, sidebar, overview, details, dialogs, quick preview |
| `src/art.rs`, `canvas.rs`, `thumbs.rs`, `timeline.rs`, `style.css` | Look and thumbnails |
| `src/update.rs` | New versions: look, download, check, replace, restart |
| `src/ffi.rs` | Connection to GnomeDesktop and GnomeAutoar, which have no up-to-date Rust packages |
| `.github/` | Builds, tests and publishes new versions |

Fundus saves to `~/.config/fundus/einstellungen.json` and `~/.local/share/fundus-merkzettel.json`, and what it knows about
new versions to `~/.local/state/fundus-update.json`. Folder colors are in the GNOME metadata.

## Tests

```sh
./bauen.sh test --no-run    # builds the tests and names the file; run that file outside of the container (trash)
FUNDUS_TEST_NETZ=smb://name@server/share <test file> --ignored network   # on a real network share
./pruefen.sh                # uses the interface with mouse and keyboard in invisible sessions, needs mutter

# builds the archive for everyone, then installs, updates and removes it on a bare system, here Debian 13
podman run --rm --security-opt label=disable -v "$PWD:/bau" -w /bau debian:13 .github/archiv-bauen.sh
podman run --rm --security-opt label=disable -v "$PWD:/fundus:ro" debian:13 /fundus/.github/archiv-pruefen.sh
```

## Publishing a new version

`./veroeffentlichen.sh 2.2.0` raises the version number and pushes. GitHub builds the program, tries it out on all systems
from [Installing](#installing) and only then publishes it. Within a day, every Fundus shows it.

## Documentation

- [Ideas](docs/ideas.md) – nothing is decided yet
- [Roadmap](docs/roadmap.md) – concrete tasks
- [Decisions](docs/decisions.md) – why things are built the way they are

## License

Copyright © 2026 Hanoj05. Fundus is under the [GPL-3.0](LICENSE): You may use, change and share it. If you share a changed
version, share its source code under the same license.
