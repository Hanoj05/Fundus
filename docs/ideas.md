# Ideas & Future

**Nothing here is decided yet** – this is the place for wild ideas. As soon as one gets concrete, it moves to
[`roadmap.md`](roadmap.md) as a task, and the reasons go to [`decisions.md`](decisions.md).

Status: 💭 just an idea · 🤔 seriously considered · ➡️ moved to the roadmap

## Replacing GNOME Files (as of 24.12.2026)
- ➡️ **Own open and save dialogs** {#i1} – Until then, GNOME Files provided them
- ➡️ **Scripts from GNOME Files** {#i21} – Offer "Send to Claude" and "Open in Claude Code" in the right-click menu

## Is it safe? (as of 24.12.2026)
- 🤔 **Backups on the overview** {#i2} – A card with a chart: every backed-up folder with its last few days.
  No mark on each folder, that is annoying
- 🤔 **Earlier versions** {#i3} – Right-click on a file shows older versions from the backup drive and brings them back
- 💭 **Copying with proof** {#i4} – After copying to a USB stick or network share, compare checksums and, if wanted, add
  a checklist, as in the NAS backup project
- 💭 **Secret warning** {#i5} – Mark files that look like keys or backup codes, in Downloads or before they are copied to
  a network share
- 🤔 **Backup by right-click** {#i14} – Set it on the folder: how often, where to, how many versions. Fundus creates ZIPs
  even while it is closed, and leaves out what can be generated again (`target`, `node_modules`). The selection can be
  changed at any time. Basis for "Earlier versions"
- 🤔 **Remember this version** {#i15} – Put a copy aside with one click before changing a file, instead of collecting
  `.bak` files next to it
- 💭 **Back up saved games** {#i16} – Postponed, Hanoj05 probably does not need it

## Homelab
- 🤔 **Servers in the sidebar** {#i6} – Computers from the SSH configuration and Samba shares as places, with a dot for
  "reachable"
- 💭 **Terminal here, on the server, too** {#i7} – In a server folder, the terminal opens right there via SSH
- 🤔 **Send to a device** {#i17} – Right-click sends to servers via SSH (like `scp`) and to the phone via Tailscale. Needs
  to be worked out well: choosing the target, progress, errors

## Working faster
- 💭 **Jump with Ctrl+K** {#i18} – Type a few letters and land in any folder, project or server
- 💭 **Collecting folder** {#i19} – Collect files from several folders, then copy, move or pack them together
- 💭 **Workspaces** {#i20} – Save several tabs under one name and open them together. Not urgent

## Projects
- 💭 **Recognize project folders** {#i8} – In the details on the right, not on the folder: unpushed commits, open changes
  or no Git at all

## Tidying up
- 🤔 **Inbox for downloads** {#i10} – Suggests where a file belongs, based on your own rules. Nothing moves before you
  click
- 💭 **Can this go?** {#i11} – Finds archives that are already extracted, old installers and very large files
- 💭 **Compare folders** {#i12} – Two similar folders side by side: what is missing where, what is newer?
- 💭 **Find text in screenshots** {#i13} – The search also reads what is written in the picture

## Fundus itself
- ➡️ **Put it on GitHub** {#i22} – Private at first, as a copy outside this computer; public once license and README are
  ready
- 💭 **Cutting with Dolphin** {#i23} – KDE marks cut files differently than GNOME, so between Fundus and Dolphin it
  becomes a copy
- 💭 **Fundus in English** {#i24} – The app only speaks German, roughly 490 texts. Many more people could use it
- ➡️ **Ready-made packages** {#i25} – So that nobody has to build Fundus. Solved with one ready-made program for all
  systems that updates itself. AUR, `.deb` and COPR could still follow
- 💭 **Ready-made for ARM** {#i26} – GitHub can build that, too, but nobody has tried Fundus on ARM yet
