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
| Tests | function tests and interface test, see [Tests](#tests) |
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

There are no ready-made packages, you build Fundus on your computer. That takes a few minutes.

### 1. Get what the build needs

Pick your system. Ubuntu 24.04 and everything based on it, like Linux Mint 22, is too old. If you want thumbnails of PDFs
on Arch, Ubuntu, Debian or openSUSE, add `papers` to the list.

#### Fedora and systems based on it, like Bazzite, Silverblue and Kinoite

With GNOME, everything except Git is already there. With KDE and other desktops, a few packages are missing, the last three
are for thumbnails:

```sh
sudo dnf install git podman gtksourceview5 gnome-desktop4 gnome-autoar gvfs gvfs-smb gvfs-mtp \
    glycin-thumbnailer gst-thumbnailers papers-thumbnailer
```

On systems with a read-only base like Kinoite and Bazzite, use `rpm-ostree install --allow-inactive` instead of
`sudo dnf install` and restart afterwards.

Fundus is built in a Podman container here, so you do not have to install Rust. The first build creates the image
`fundus-bau:<Fedora version>` (about 1.5 GB) and the volume `fundus-cargo`. To get rid of them:
`podman rmi fundus-bau:45; podman volume rm fundus-cargo`.

#### Arch and systems based on it

```sh
sudo pacman -S --needed git base-devel rust gtk4 libadwaita gtksourceview5 poppler-glib gnome-desktop-4 gnome-autoar \
    gvfs gvfs-smb gvfs-mtp xdg-utils glycin gst-thumbnailers
```

#### Ubuntu 26.04 or newer

```sh
sudo apt install git cargo libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libpoppler-glib-dev \
    libgnome-desktop-4-dev libgnome-autoar-0-dev gvfs-backends xdg-utils glycin-thumbnailers gst-video-thumbnailer
```

#### Debian 13

The Rust that comes with Debian 13 is too old, `rustup` gets a newer one:

```sh
sudo apt install git gcc rustup libgtk-4-dev libadwaita-1-dev libgtksourceview-5-dev libpoppler-glib-dev \
    libgnome-desktop-4-dev libgnome-autoar-0-dev gvfs-backends xdg-utils ffmpegthumbnailer
rustup default stable
```

#### openSUSE Tumbleweed

```sh
sudo zypper install git cargo gtk4-devel libadwaita-devel gtksourceview5-devel libpoppler-glib-devel \
    libgnome-desktop-4-devel gnome-autoar-devel gvfs gvfs-backends gvfs-backend-samba xdg-utils desktop-file-utils \
    gst-thumbnailers
```

#### Other systems

You need GTK ≥ 4.18, libadwaita ≥ 1.7, GLib ≥ 2.84 and Rust ≥ 1.92, plus GtkSourceView 5, Poppler with GLib, GNOME
Desktop 4 and GNOME Autoar. The installer says which libraries are missing or too old.

### 2. Build and install

```sh
git clone https://github.com/Hanoj05/Fundus.git
cd Fundus
./install.sh               # build and install for the current user, without root
./install.sh --standard    # the same, and Fundus replaces your file manager
./install.sh --zurueck     # your old file manager is the default again, Fundus stays installed
./install.sh --entfernen   # the same, and Fundus is removed
```

## Updating

Run `git pull && ./install.sh`, then close all Fundus windows and open it again. Settings, notes and the choice of your
file manager are kept. Also run `./install.sh` once after a big system upgrade, so Fundus matches the new libraries.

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
| `src/ffi.rs` | Connection to GnomeDesktop and GnomeAutoar, which have no up-to-date Rust packages |

Fundus saves to `~/.config/fundus/einstellungen.json` and `~/.local/share/fundus-merkzettel.json`. Folder colors are in the
GNOME metadata.

## Tests

```sh
./bauen.sh test --no-run    # builds the tests and names the file; run that file outside of the container (trash)
FUNDUS_TEST_NETZ=smb://name@server/share <test file> --ignored network   # on a real network share
./pruefen.sh                # uses the interface with mouse and keyboard in invisible sessions, needs mutter
```

## Documentation

- [Ideas](docs/ideas.md) – nothing is decided yet
- [Roadmap](docs/roadmap.md) – concrete tasks
- [Decisions](docs/decisions.md) – why things are built the way they are

## License

Copyright © 2026 Hanoj05. Fundus is under the [GPL-3.0](LICENSE): You may use, change and share it. If you share a changed
version, share its source code under the same license.
