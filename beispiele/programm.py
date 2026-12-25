"""Dateioperationen ohne UI. Alles hier läuft blockierend in einem Arbeits-Thread."""

import os
import uuid
from datetime import datetime

import gi

gi.require_version("GnomeAutoar", "0.1")
from gi.repository import Gio, GLib, GnomeAutoar

NOFOLLOW = Gio.FileQueryInfoFlags.NOFOLLOW_SYMLINKS
DIR = Gio.FileType.DIRECTORY
IOError_ = Gio.IOErrorEnum

ARCHIVES = {
    ".zip": (GnomeAutoar.Format.ZIP, GnomeAutoar.Filter.NONE),
    ".tar.xz": (GnomeAutoar.Format.TAR, GnomeAutoar.Filter.XZ),
    ".tar.gz": (GnomeAutoar.Format.TAR, GnomeAutoar.Filter.GZIP),
    ".7z": (getattr(GnomeAutoar.Format, "7ZIP"), GnomeAutoar.Filter.NONE),
}


class Cancelled(Exception):
    pass


def is_error(err, *codes):
    return any(err.matches(Gio.io_error_quark(), c) for c in codes)


def file_type(file):
    """Typ ohne Symlinks zu folgen, None wenn nichts existiert."""
    try:
        return file.query_info("standard::type", NOFOLLOW, None).get_file_type()
    except GLib.Error as e:
        if is_error(e, IOError_.NOT_FOUND):
            return None
        raise


def split_name(name, is_dir=False):
    """Trennt Name und Endung; „.tar.gz“ bleibt zusammen, „.bashrc“ hat keine Endung."""
    if is_dir:
        return name, ""
    stem, ext = os.path.splitext(name)
    if stem.endswith(".tar"):
        stem, ext = stem[:-4], ".tar" + ext
    return stem, ext


def unique(file, suffix="", is_dir=False):
    """Freier Name neben `file`: „a (2).txt“ oder mit suffix „a (Kopie).txt“."""
    parent = file.get_parent()
    stem, ext = split_name(file.get_basename(), is_dir)
    n = 1
    while file_type(file) is not None:
        if suffix:
            label = suffix if n == 1 else f"{suffix} {n}"
        else:
            label = str(n + 1)
        file = parent.get_child(f"{stem} ({label}){ext}")
        n += 1
    return file


def children(folder, attributes="standard::name", cancellable=None):
    enum = folder.enumerate_children(attributes, NOFOLLOW, cancellable)
    try:
        return list(enum)
    finally:
        enum.close(None)


def tree_size(files, cancellable=None):
    """(Bytes, Anzahl) aller enthaltenen Dateien; Unlesbares wird übersprungen."""
    size = count = 0
    stack = list(files)
    while stack:
        if cancellable and cancellable.is_cancelled():
            raise Cancelled
        file = stack.pop()
        try:
            info = file.query_info("standard::type,standard::size", NOFOLLOW, cancellable)
            count += 1
            if info.get_file_type() == DIR:
                stack += [file.get_child(c.get_name()) for c in children(file, cancellable=cancellable)]
            else:
                size += info.get_size()
        except GLib.Error:
            continue
    return size, count


def same_file(a, b):
    def ident(f):
        info = f.query_info("id::file,id::filesystem", NOFOLLOW, None)
        return info.get_attribute_string("id::file"), info.get_attribute_string("id::filesystem")

    if a.equal(b):
        return True
    try:
        ident_a = ident(a)
        return ident_a[0] is not None and ident_a == ident(b)
    except GLib.Error:
        return False


def is_inside(file, folder):
    """Liegt `file` in `folder` (oder ist es selbst)? Löst lokale Symlinks im Pfad auf."""
    a, b = file.get_path(), folder.get_path()
    if a and b:
        a, b = os.path.realpath(a), os.path.realpath(b)
        return a == b or a.startswith(b.rstrip("/") + "/")
    return file.equal(folder) or file.has_prefix(folder)


class Job:
    """Ein Vorgang. `work(job)` ruft die Methoden unten auf.

    `ask(job, src, dst, merge, replaceable)` läuft im Arbeits-Thread und liefert
    (Antwort, für_alle) mit Antwort aus skip/rename/replace/cancel.
    Was tatsächlich passiert ist, steht in created/moved/trashed/renamed; daraus folgt undo_work().
    """

    def __init__(self, title, work, ask=None):
        self.title, self.work, self.ask = title, work, ask
        self.cancellable = Gio.Cancellable()
        self.cancelled = False
        self.done = self.total = 0
        self.detail = ""
        self.errors = []
        self.created, self.moved, self.trashed, self.renamed = [], [], [], []
        self.untrashable = []
        self.policy = {}

    def run(self):
        try:
            self.work(self)
        except Cancelled:
            self.cancelled = True
        except GLib.Error as e:
            if is_error(e, IOError_.CANCELLED):
                self.cancelled = True
            else:
                self.errors.append(("", e.message))
        except Exception as e:  # der Thread darf nie still sterben
            self.errors.append(("", f"{type(e).__name__}: {e}"))
        return self

    def undo_work(self):
        created, moved, trashed = list(self.created), list(self.moved), list(self.trashed)
        renamed = [(new, old.get_basename()) for old, new in self.renamed]
        if not (created or moved or trashed or renamed):
            return None

        def work(job):
            job.rename(renamed)
            job.move_back(moved)
            job.trash(created)
            job.restore_paths(trashed)

        return work

    # ---- Hilfen

    def check(self):
        if self.cancellable.is_cancelled():
            raise Cancelled

    def fail(self, file, err):
        if is_error(err, IOError_.CANCELLED):
            raise Cancelled
        self.errors.append((file.get_basename() or file.get_uri(), err.message))
        if is_error(err, IOError_.NO_SPACE):
            raise Cancelled

    def _measure(self, files):
        self.detail = "Wird vorbereitet …"
        self.total = tree_size(files, self.cancellable)[0]

    # ---- Kopieren und Verschieben

    def transfer(self, files, dest, move=False):
        def filesystem(f):
            try:
                info = f.query_info("id::filesystem", Gio.FileQueryInfoFlags.NONE, None)
                return info.get_attribute_string("id::filesystem")
            except GLib.Error:
                return None

        dest_fs = filesystem(dest)
        if not move or any(filesystem(f) != dest_fs for f in files):
            self._measure(files)
        for file in files:
            self.check()
            try:
                info = file.query_info("standard::name,standard::copy-name", NOFOLLOW, None)
                name = info.get_attribute_as_string("standard::copy-name") or file.get_basename()
                self._transfer(file, dest.get_child(name), move, True, self.moved)
            except GLib.Error as e:
                self.fail(file, e)

    def _transfer(self, src, dst, move, record, pairs):
        """Liefert True nur, wenn src vollständig am Ziel angekommen ist."""
        self.check()
        self.detail = src.get_basename()
        info = src.query_info("standard::type,standard::size", NOFOLLOW, self.cancellable)
        is_dir = info.get_file_type() == DIR
        mode = "new"

        if is_dir and is_inside(dst.get_parent(), src):
            self.errors.append((src.get_basename(), "Ein Ordner kann nicht in sich selbst abgelegt werden."))
            return False

        existing = file_type(dst)
        if existing is not None and same_file(src, dst):
            if move:
                return False
            dst = unique(dst, "Kopie", is_dir)
        elif existing is not None:
            merge = is_dir and existing == DIR
            answer = self._conflict(src, dst, merge, merge or not (is_dir or existing == DIR))
            if answer == "skip":
                self.done += info.get_size()
                return False
            if answer == "rename":
                dst = unique(dst, "", is_dir)
            else:
                mode = "merge" if merge else "replace"

        if move and mode != "merge":
            flags = Gio.FileCopyFlags.NOFOLLOW_SYMLINKS | Gio.FileCopyFlags.NO_FALLBACK_FOR_MOVE
            if mode == "replace":
                flags |= Gio.FileCopyFlags.OVERWRITE
            try:
                src.move(dst, flags, self.cancellable, None)
                self.done += info.get_size()
                pairs.append((src, dst))
                return True
            except GLib.Error as e:
                if not is_error(e, IOError_.NOT_SUPPORTED, IOError_.WOULD_RECURSE):
                    self.fail(src, e)
                    return False
            # anderes Dateisystem: kopieren, dann Quelle löschen

        if not is_dir:
            start = self.done
            try:
                self._copy_file(src, dst, mode == "replace")
                self.done = start + info.get_size()
            except GLib.Error as e:
                self.fail(src, e)
                return False
            if move:
                try:
                    src.delete(self.cancellable)
                except GLib.Error as e:
                    self.fail(src, e)
                    return False
                pairs.append((src, dst))
            elif record and mode == "new":
                self.created.append(dst)
            return True

        try:
            if mode == "new":
                dst.make_directory(self.cancellable)
                if record and not move:
                    self.created.append(dst)
            names = [c.get_name() for c in children(src, cancellable=self.cancellable)]
        except GLib.Error as e:
            self.fail(src, e)
            return False

        complete, moved = True, []
        try:
            for name in names:
                try:
                    ok = self._transfer(
                        src.get_child(name), dst.get_child(name), move, record and mode == "merge", moved
                    )
                except GLib.Error as e:
                    self.fail(src.get_child(name), e)
                    ok = False
                complete = complete and ok
        except Cancelled:
            pairs += moved
            raise
        if mode == "new":
            try:
                src.copy_attributes(dst, Gio.FileCopyFlags.NOFOLLOW_SYMLINKS, None)
            except GLib.Error:
                pass  # z. B. FAT ohne Unix-Rechte
        if move and complete:
            try:
                src.delete(self.cancellable)  # löscht nur leere Ordner
            except GLib.Error as e:
                pairs += moved
                self.fail(src, e)
                return False
        pairs += [(src, dst)] if move and complete and mode == "new" else moved
        return complete

    def _conflict(self, src, dst, merge, replaceable):
        key = (merge, replaceable)
        answer = self.policy.get(key)
        if answer is None:
            answer, for_all = self.ask(self, src, dst, merge, replaceable) if self.ask else ("skip", True)
            if for_all:
                self.policy[key] = answer
        if answer == "cancel":
            raise Cancelled
        return "skip" if answer == "replace" and not replaceable else answer

    def _copy_file(self, src, dst, replace):
        """Kopiert über eine Zwischendatei: Ein Abbruch hinterlässt nie eine halbe oder zerstörte Zieldatei."""
        start = self.done

        def progress(current, _total, *_):
            self.done = start + current

        flags = Gio.FileCopyFlags.NOFOLLOW_SYMLINKS
        over = Gio.FileCopyFlags.OVERWRITE if replace else Gio.FileCopyFlags.NONE
        if not dst.is_native():
            # shortcut: Netzlaufwerke ohne Zwischendatei, weil z. B. MTP kein Umbenennen beim Verschieben kann
            try:
                src.copy(dst, flags | over, self.cancellable, progress)
            except GLib.Error as e:
                if not replace and not is_error(e, IOError_.EXISTS):
                    self._discard(dst)
                raise
        else:
            part = dst.get_parent().get_child(f".ablage-{uuid.uuid4().hex}.part")
            try:
                src.copy(part, flags, self.cancellable, progress)
                part.move(dst, flags | over | Gio.FileCopyFlags.NO_FALLBACK_FOR_MOVE, None, None)
            except GLib.Error:
                self._discard(part)
                raise

    @staticmethod
    def _discard(file):
        try:
            file.delete(None)
        except GLib.Error:
            pass

    def move_back(self, pairs):
        for src, dst in reversed(pairs):
            self.check()
            try:
                self._ensure_parent(src)
                self._transfer(dst, src, True, True, self.moved)
            except GLib.Error as e:
                self.fail(dst, e)

    def _ensure_parent(self, file):
        try:
            file.get_parent().make_directory_with_parents(None)
        except GLib.Error as e:
            if not is_error(e, IOError_.EXISTS):
                raise

    # ---- Anlegen

    def make_folder(self, parent, name):
        folder = parent.get_child(name)
        folder.make_directory(self.cancellable)
        self.created.append(folder)
        return folder

    def make_file(self, parent, name, template=None):
        file = parent.get_child(name)
        if template:
            self._copy_file(template, file, False)
        else:
            file.create(Gio.FileCreateFlags.NONE, self.cancellable).close(None)
        self.created.append(file)

    def write_file(self, parent, name, data):
        file = unique(parent.get_child(name))
        stream = file.create(Gio.FileCreateFlags.NONE, self.cancellable)
        self.created.append(file)
        stream.write_all(data, self.cancellable)
        stream.close(None)

    def link(self, files, dest):
        for file in files:
            self.check()
            try:
                target = unique(dest.get_child(f"Verknüpfung mit {file.get_basename()}"))
                target.make_symbolic_link(file.get_path() or file.get_uri(), self.cancellable)
                self.created.append(target)
            except GLib.Error as e:
                self.fail(file, e)

    def rename(self, pairs):
        """Benennt [(Datei, neuer Name)] um, ganz oder gar nicht; Tausch a↔b ist erlaubt."""
        pairs = [(f, n) for f, n in pairs if f.get_basename() != n]
        steps = []
        sources = {f.get_uri() for f, _ in pairs}
        targets = [f.get_parent().get_child(n).get_uri() for f, n in pairs]
        if len(set(targets)) < len(targets):
            raise ValueError("Mehrere Dateien bekämen denselben Namen.")
        swap = bool(sources & set(targets))
        try:
            current = []
            for file, name in pairs:
                self.check()
                step = file
                if swap:
                    step = file.set_display_name(f".ablage-{uuid.uuid4().hex}.part", None)
                    steps.append((step, file.get_basename()))
                current.append((file, step, name))
            result = []
            for file, step, name in current:
                new = step.set_display_name(name, None)
                steps.append((new, step.get_basename()))
                result.append((file, new))
        except (GLib.Error, Cancelled):
            for file, old in reversed(steps):
                file.set_display_name(old, None)
            raise
        self.renamed += result

    # ---- Löschen und Wiederherstellen

    def trash(self, files):
        for file in files:
            self.check()
            self.detail = file.get_basename()
            try:
                file.trash(self.cancellable)
                self.trashed.append(file)
            except GLib.Error as e:
                if is_error(e, IOError_.NOT_SUPPORTED):
                    self.untrashable.append(file)
                else:
                    self.fail(file, e)

    def delete(self, files):
        for file in files:
            try:
                self._delete(file)
            except GLib.Error as e:
                self.fail(file, e)

    def _delete(self, file):
        self.check()
        self.detail = file.get_basename()
        try:
            file.delete(self.cancellable)
        except GLib.Error as e:
            if not is_error(e, IOError_.NOT_EMPTY):
                raise
            for child in children(file, cancellable=self.cancellable):
                self._delete(file.get_child(child.get_name()))
            file.delete(self.cancellable)

    def empty_trash(self):
        root = Gio.File.new_for_uri("trash:///")
        self.delete([root.get_child(c.get_name()) for c in children(root)])

    def restore(self, items):
        """Stellt trash:///-Einträge am Ursprungsort wieder her."""
        for item in items:
            self.check()
            try:
                info = item.query_info("trash::orig-path", NOFOLLOW, None)
                original = Gio.File.new_for_path(info.get_attribute_byte_string("trash::orig-path"))
                self._ensure_parent(original)
                pairs = []
                self._transfer(item, original, True, True, pairs)
                # Rückgängig heißt hier: wieder in den Papierkorb
                self.created += [dst for _, dst in pairs]
            except GLib.Error as e:
                self.fail(item, e)

    def restore_paths(self, files):
        if not files:
            return
        root = Gio.File.new_for_uri("trash:///")
        newest = {}
        for info in children(root, "standard::name,trash::orig-path,trash::deletion-date"):
            path = info.get_attribute_byte_string("trash::orig-path")
            date = info.get_attribute_string("trash::deletion-date") or ""
            if path and date >= newest.get(path, ("", None))[0]:
                newest[path] = (date, root.get_child(info.get_name()))
        found = []
        for file in files:
            if file.get_path() in newest:
                found.append(newest[file.get_path()][1])
            else:
                self.errors.append((file.get_basename(), "Nicht mehr im Papierkorb."))
        self.restore(found)

    # ---- Archive

    def compress(self, files, dest, name, ext, password=None):
        output = unique(dest.get_child(name + ext))
        self._measure(files)
        arc = GnomeAutoar.Compressor.new(files, output, *ARCHIVES[ext], False)
        arc.set_output_is_dest(True)
        if password:
            arc.set_passphrase(password)
        self._run_archive(arc, output)
        self.created.append(output)

    def extract(self, archive, dest, ask_password=None):
        arc = GnomeAutoar.Extractor.new(archive, dest)
        output = None

        def decide(_arc, target, _files):
            nonlocal output
            output = unique(target, is_dir=True)
            return output

        def password(_arc):
            self.detail = "Passwort erforderlich"
            answer = ask_password(archive) if ask_password else None
            if answer is None:
                self.cancellable.cancel()
            return answer

        arc.connect("decide-destination", decide)
        arc.connect("request-passphrase", password)
        arc.connect("scanned", lambda a, _n: setattr(self, "total", a.get_total_size()))
        self._run_archive(arc, lambda: output)
        if output:
            self.created.append(output)

    def _run_archive(self, arc, output):
        error = None

        def on_error(_arc, err):
            nonlocal error
            error = err

        arc.connect("error", on_error)
        arc.connect("progress", lambda _a, size, _n: setattr(self, "done", size))
        arc.start(self.cancellable)
        if error or self.cancellable.is_cancelled():
            # `output` wurde von uns unter freiem Namen angelegt, darf also weg
            partial = output() if callable(output) else output
            if partial and file_type(partial) is not None:
                cancellable, self.cancellable = self.cancellable, Gio.Cancellable()
                self._delete(partial)
                self.cancellable = cancellable
            if error and not self.cancellable.is_cancelled():
                raise error
            raise Cancelled


def batch_names(files, mode, a, b="", start=1):
    """Neue Namen für mehrere Dateien.

    replace: a durch b ersetzen. template: a mit [Name], [Nummer], [Datum]; Endung bleibt.
    """
    result = []
    for i, (name, is_dir) in enumerate(files):
        if mode == "replace":
            result.append(name.replace(a, b) if a else name)
            continue
        stem, ext = split_name(name, is_dir)
        width = len(str(start + len(files) - 1))
        new = a.replace("[Nummer]", str(start + i).zfill(width))
        new = new.replace("[Datum]", datetime.now().strftime("%Y-%m-%d")).replace("[Name]", stem)
        result.append(new + ext)
    return result
