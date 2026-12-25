//! Prüft die Dateioperationen an echten Dateien in einem Wegwerfordner.

use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

/// Wegwerfordner mit a/ und b/; im Home, weil der Papierkorb auf tmpfs nicht unterstützt wird.
struct Dir(PathBuf);

impl Dir {
    fn new() -> Self {
        Self::at(&glib::home_dir())
    }

    fn at(parent: &Path) -> Self {
        let dir = parent.join(format!(".fundus-test-{}", glib::uuid_string_random()));
        fs::create_dir_all(dir.join("a")).unwrap();
        fs::create_dir(dir.join("b")).unwrap();
        Self(dir)
    }

    fn p(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    fn g(&self, name: &str) -> gio::File {
        gio::File::for_path(self.p(name))
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.p(name), text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.p(name)).unwrap()
    }

    fn fill(&self) {
        fs::create_dir(self.p("a/sub")).unwrap();
        self.write("a/sub/x.txt", "neu");
        self.write("a/sub/y.txt", "y");
        symlink("/nicht/da", self.p("a/sub/link")).unwrap();
    }

    fn tree(&self, name: &str) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(dir).unwrap().map(Result::unwrap) {
                let kind = entry.file_type().unwrap();
                let text = if kind.is_file() { String::from_utf8_lossy(&fs::read(entry.path()).unwrap()).into() } else { format!("{kind:?}") };
                out.insert(entry.path().strip_prefix(root).unwrap().to_str().unwrap().into(), text);
                if kind.is_dir() {
                    walk(root, &entry.path(), out);
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.p(name), &self.p(name), &mut out);
        out
    }

    fn names(&self, name: &str) -> Vec<String> {
        self.tree(name).into_keys().collect()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).unwrap();
    }
}

fn run(work: impl Fn(&mut Job) -> Res + 'static) -> Job {
    Job::default().run(&Work::new(work))
}

fn run_asking(ask: impl Fn(Conflict) -> (Answer, bool) + 'static, work: impl Fn(&mut Job) -> Res + 'static) -> Job {
    Job { ask: Some(Box::new(ask)), ..Default::default() }.run(&Work::new(work))
}

fn transfer(from: gio::File, to: gio::File, moving: bool) -> impl Fn(&mut Job) -> Res {
    move |j| j.transfer(std::slice::from_ref(&from), &to, moving)
}

#[track_caller]
fn ok(job: Job) -> Job {
    assert_eq!(job.errors, []);
    assert!(!job.cancelled);
    job
}

#[track_caller]
fn undo(job: &Job) -> Job {
    ok(Job::default().run(&job.undo_work().unwrap()))
}

#[test]
fn copy_and_undo() {
    let d = Dir::new();
    d.fill();
    fs::set_permissions(d.p("a/sub/x.txt"), fs::Permissions::from_mode(0o751)).unwrap();
    let job = ok(run(transfer(d.g("a/sub"), d.g("b"), false)));
    assert_eq!(d.tree("a"), d.tree("b"));
    assert_eq!(fs::metadata(d.p("b/sub/x.txt")).unwrap().permissions().mode() & 0o777, 0o751);
    assert_eq!(fs::read_link(d.p("b/sub/link")).unwrap(), Path::new("/nicht/da"));
    assert_eq!(job.progress.done.load(Relaxed), job.progress.total.load(Relaxed));
    assert!(!d.names("").iter().any(|n| n.contains(".part")));
    undo(&job);
    assert!(d.names("b").is_empty());
}

#[test]
fn copy_beside_itself() {
    let d = Dir::new();
    d.write("a/f.tar.gz", "1");
    for _ in 0..2 {
        ok(run(transfer(d.g("a/f.tar.gz"), d.g("a"), false)));
    }
    assert_eq!(d.names("a"), ["f (Kopie 2).tar.gz", "f (Kopie).tar.gz", "f.tar.gz"]);
}

#[test]
fn folder_into_itself() {
    let d = Dir::new();
    d.fill();
    symlink(d.p("a/sub"), d.p("alias")).unwrap();
    for dest in ["a/sub", "alias"] {
        for moving in [false, true] {
            assert_eq!(run(transfer(d.g("a/sub"), d.g(dest), moving)).errors.len(), 1);
        }
    }
    assert_eq!(d.names("a/sub").len(), 3);
}

#[test]
fn move_onto_itself_through_symlink_keeps_file() {
    let d = Dir::new();
    d.write("a/f", "wichtig");
    symlink(d.p("a"), d.p("alias")).unwrap();
    run_asking(|_| (Answer::Replace, true), transfer(d.g("a/f"), d.g("alias"), true));
    assert_eq!(d.read("a/f"), "wichtig");
}

#[test]
fn merge_answers() {
    let d = Dir::new();
    d.fill();
    for (answer, x) in [(Answer::Skip, "alt"), (Answer::Replace, "neu"), (Answer::Rename, "alt")] {
        fs::remove_dir_all(d.p("b")).unwrap();
        fs::create_dir_all(d.p("b/sub")).unwrap();
        d.write("b/sub/x.txt", "alt");
        d.write("b/sub/z.txt", "z");
        let ask = move |c: Conflict| (if c.merge { Answer::Replace } else { answer }, false);
        ok(run_asking(ask, transfer(d.g("a/sub"), d.g("b"), false)));
        assert_eq!(d.read("b/sub/x.txt"), x);
        assert_eq!(d.read("b/sub/z.txt"), "z");
        assert_eq!(d.p("b/sub/x (2).txt").exists(), answer == Answer::Rename);
    }
}

#[test]
fn move_merge_skip_keeps_source() {
    let d = Dir::new();
    d.fill();
    fs::create_dir(d.p("b/sub")).unwrap();
    d.write("b/sub/x.txt", "alt");
    let before = d.tree("a");
    let ask = |c: Conflict| (if c.merge { Answer::Replace } else { Answer::Skip }, true);
    let job = ok(run_asking(ask, transfer(d.g("a/sub"), d.g("b"), true)));
    assert_eq!(d.read("a/sub/x.txt"), "neu");
    assert!(!d.p("a/sub/y.txt").exists());
    undo(&job);
    assert_eq!(d.tree("a"), before);
}

#[test]
fn file_never_replaces_folder() {
    let d = Dir::new();
    d.write("a/n", "datei");
    fs::create_dir(d.p("b/n")).unwrap();
    d.write("b/n/inhalt", "wichtig");
    run_asking(|_| (Answer::Replace, true), transfer(d.g("a/n"), d.g("b"), true));
    assert_eq!(d.read("b/n/inhalt"), "wichtig");
    assert_eq!(d.read("a/n"), "datei");
}

#[test]
fn move_across_filesystems() {
    let (d, other) = (Dir::new(), Dir::at(Path::new("/dev/shm")));
    d.fill();
    let before = d.tree("a");
    let job = ok(run(transfer(d.g("a/sub"), other.g("b"), true)));
    assert_eq!(other.tree("b"), before);
    assert!(d.names("a").is_empty());
    assert_eq!(job.moved.len(), 1);
    undo(&job);
    assert_eq!(d.tree("a"), before);
}

#[test]
fn cancel_keeps_target() {
    let (d, other) = (Dir::new(), Dir::at(Path::new("/dev/shm")));
    d.write("a/big", &"n".repeat(50_000_000));
    other.write("b/big", "alt");
    let progress = Arc::new(Progress::default());
    let stop = progress.clone();
    let ask: Ask = Box::new(move |_| {
        stop.cancellable.cancel();
        (Answer::Replace, true)
    });
    let job = Job { ask: Some(ask), progress, ..Default::default() }
        .run(&Work::new(transfer(d.g("a/big"), other.g("b"), true)));
    assert!(job.cancelled);
    assert_eq!(other.names("b"), ["big"]);
    assert_eq!(other.read("b/big"), "alt");
    assert!(d.p("a/big").exists());
}

#[test]
fn unreadable_is_reported() {
    let d = Dir::new();
    d.fill();
    fs::set_permissions(d.p("a/sub/x.txt"), fs::Permissions::from_mode(0)).unwrap();
    if fs::read(d.p("a/sub/x.txt")).is_ok() {
        return; // root darf alles
    }
    let job = run(transfer(d.g("a/sub"), d.g("b"), false));
    assert_eq!(job.errors.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["x.txt"]);
    assert!(d.p("b/sub/y.txt").exists());
}

#[test]
fn rename_swap_and_rollback() {
    let d = Dir::new();
    for n in ["1", "2", "3"] {
        d.write(&format!("a/{n}"), n);
    }
    let content = || ["1", "2", "3"].map(|n| d.read(&format!("a/{n}"))).concat();
    let swap = [(d.g("a/1"), "2".to_string()), (d.g("a/2"), "1".to_string())];
    let job = ok(run(move |j| j.rename(&swap)));
    assert_eq!(content(), "213");
    undo(&job);
    assert_eq!(content(), "123");
    let clash = [(d.g("a/1"), "neu".to_string()), (d.g("a/2"), "3".to_string())];
    assert_eq!(run(move |j| j.rename(&clash)).errors.len(), 1);
    assert_eq!(content(), "123");
    let twice = [(d.g("a/1"), "x".to_string()), (d.g("a/2"), "x".to_string())];
    assert_eq!(run(move |j| j.rename(&twice)).errors.len(), 1);
    assert_eq!(content(), "123");
}

#[test]
fn trash_undo_redo() {
    let d = Dir::new();
    d.fill();
    let (before, sub) = (d.tree("a"), d.g("a/sub"));
    let job = ok(run(move |j| j.trash(&[sub.clone()])));
    assert!(job.untrashable.is_empty());
    assert!(d.names("a").is_empty());
    let back = undo(&job);
    assert_eq!(d.tree("a"), before);
    assert_eq!(back.created.len(), 1);
}

#[test]
fn delete_does_not_follow_symlinks() {
    let d = Dir::new();
    d.fill();
    d.write("b/wichtig", "w");
    symlink(d.p("b"), d.p("a/sub/ordnerlink")).unwrap();
    let sub = d.g("a/sub");
    ok(run(move |j| j.delete(&[sub.clone()])));
    assert!(d.names("a").is_empty());
    assert!(d.p("b/wichtig").exists());
}

#[test]
fn archives() {
    let d = Dir::new();
    d.fill();
    fs::remove_file(d.p("a/sub/link")).unwrap();
    for ext in [".zip", ".tar.xz", ".tar.gz", ".7z"] {
        let (sub, b) = (d.g("a/sub"), d.g("b"));
        ok(run(move |j| j.compress(&[sub.clone()], &b, "arc", ext, None)));
        let (arc, b) = (d.g(&format!("b/arc{ext}")), d.g("b"));
        ok(run(move |j| j.extract(&arc, &b, || None)));
        let found: Vec<_> = d.tree("b").into_iter().filter(|(n, _)| n.ends_with("x.txt")).map(|(_, t)| t).collect();
        assert_eq!(found, ["neu"], "{ext}");
        fs::remove_dir_all(d.p("b")).unwrap();
        fs::create_dir(d.p("b")).unwrap();
    }
}

#[test]
fn encrypted_zip() {
    let d = Dir::new();
    d.fill();
    fs::remove_file(d.p("a/sub/link")).unwrap();
    let (sub, b) = (d.g("a/sub"), d.g("b"));
    ok(run(move |j| j.compress(&[sub.clone()], &b, "arc", ".zip", Some("geheim"))));
    let extract = |password: Option<&'static str>| {
        let (arc, b) = (d.g("b/arc.zip"), d.g("b"));
        run(move |j| j.extract(&arc, &b, move || password.map(Into::into)))
    };
    assert!(extract(None).cancelled);
    assert_eq!(d.names("b"), ["arc.zip"]);
    assert_eq!(extract(Some("falsch")).errors.len(), 1);
    ok(extract(Some("geheim")));
    assert!(d.tree("b").iter().any(|(n, t)| n.ends_with("x.txt") && t == "neu"));
}

#[test]
fn names() {
    assert_eq!(split_name(".bashrc", false), (".bashrc", ""));
    assert_eq!(split_name("a.b", true), ("a.b", ""));
    assert_eq!(split_name("x.tar.gz", false), ("x", ".tar.gz"));
    assert_eq!(split_name("ü.txt", false), ("ü", ".txt"));
    let files = [("a.jpg".to_string(), false), ("b.jpg".to_string(), false)];
    assert_eq!(template_names(&files, "Urlaub [Nummer]", 9), ["Urlaub 09.jpg", "Urlaub 10.jpg"]);
    let d = Dir::new();
    symlink("/nicht/da", d.p("a/n")).unwrap();
    assert_eq!(name_of(&unique(&d.g("a/n"), "", false).unwrap()), "n (2)");
}

/// Braucht eine beschreibbare Netzwerkfreigabe, die GNOME schon eingebunden hat:
/// FUNDUS_TEST_NETZ=smb://name@server/freigabe <Testdatei> --ignored network
/// Arbeitet nur in einem eigenen Ordner, den der Test am Ende wieder löscht.
#[test]
#[ignore]
fn network_share() {
    struct Remote(gio::File);
    impl Drop for Remote {
        fn drop(&mut self) {
            let dir = self.0.clone();
            ok(run(move |j| j.delete(std::slice::from_ref(&dir))));
        }
    }
    let share = gio::File::for_uri(&std::env::var("FUNDUS_TEST_NETZ").expect("FUNDUS_TEST_NETZ fehlt"));
    let remote = Remote(share.child(format!("fundus-test-{}", glib::uuid_string_random())));
    remote.0.make_directory(gio::Cancellable::NONE).unwrap();
    let r = |name: &str| remote.0.resolve_relative_path(name);
    let read = |name: &str| String::from_utf8(r(name).load_contents(gio::Cancellable::NONE).unwrap().0.to_vec()).unwrap();
    let there = |name: &str| r(name).query_exists(gio::Cancellable::NONE);
    let list = |name: &str| {
        let mut names: Vec<_> = children(&r(name), "standard::name", None).unwrap()
            .into_iter().map(|i| i.name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    };
    let d = Dir::new();
    d.fill();
    fs::remove_file(d.p("a/sub/link")).unwrap();
    d.write("a/sub/Größe & Übersicht #1 100%.txt", "ü");

    // hoch, zurückholen, vergleichen
    ok(run(transfer(d.g("a/sub"), r(""), false)));
    assert_eq!(read("sub/Größe & Übersicht #1 100%.txt"), "ü");
    ok(run(transfer(r("sub"), d.g("b"), false)));
    assert_eq!(d.tree("a"), d.tree("b"));

    // gleicher Name: ersetzen und rückgängig machen
    d.write("a/x.txt", "ersetzt");
    let job = ok(run_asking(|_| (Answer::Replace, false), transfer(d.g("a/x.txt"), r("sub"), false)));
    assert_eq!(read("sub/x.txt"), "ersetzt");
    drop(job);

    // anlegen, umbenennen, verschieben, jeweils mit Rückgängig
    let root = r("");
    let made = ok(run(move |j| j.make_folder(&root, "Neu").map(|_| ())));
    let file = r("sub/y.txt");
    let renamed = ok(run(move |j| j.rename(&[(file.clone(), "z.txt".into())])));
    assert!(there("sub/z.txt") && !there("sub/y.txt"));
    undo(&renamed);
    assert!(there("sub/y.txt"));
    let moved = ok(run(transfer(r("sub/y.txt"), r("Neu"), true)));
    assert!(there("Neu/y.txt") && !there("sub/y.txt"));
    undo(&moved);
    assert!(there("sub/y.txt"));
    // ohne Papierkorb wird nichts still gelöscht, die Oberfläche fragt nach
    assert!(undo(&made).untrashable.len() == 1 && there("Neu"));
    ok(run({ let neu = r("Neu"); move |j| j.delete(std::slice::from_ref(&neu)) }));

    // Archiv auf der Freigabe
    let (sub, root) = (r("sub"), r(""));
    ok(run(move |j| j.compress(&[sub.clone()], &root, "arc", ".zip", None)));
    let (arc, root) = (r("arc.zip"), r(""));
    ok(run(move |j| j.extract(&arc, &root, || None)));
    assert!(list("").len() == 3, "{:?}", list(""));

    // Abbrechen lässt nichts Halbes liegen
    let big = fs::File::create(d.p("a/gross")).unwrap();
    big.set_len(400 << 20).unwrap();
    let job = Job::default();
    let progress = job.progress.clone();
    std::thread::spawn(move || {
        while progress.done.load(Relaxed) < 8 << 20 {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        progress.cancellable.cancel();
    });
    assert!(job.run(&Work::new(transfer(d.g("a/gross"), r(""), false))).cancelled);
    assert!(!list("").iter().any(|n| n.contains("gross")), "{:?}", list(""));

    // kein Papierkorb: melden statt löschen
    let file = r("sub/x.txt");
    let job = run(move |j| j.trash(std::slice::from_ref(&file)));
    println!("Papierkorb auf der Freigabe: {} nicht möglich, {} im Papierkorb", job.untrashable.len(), job.trashed.len());
    assert!(job.untrashable.len() == 1 && there("sub/x.txt"));

    // herunter verschieben
    ok(run(transfer(r("sub/y.txt"), d.g("b"), true)));
    assert!(!there("sub/y.txt") && d.read("b/y.txt") == "y");
}
