//! Une installation qui se met à jour seule, et qui reste entière quand ça tourne mal.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use testkit::{Person, Publisher, World, package};
use unisson_core::Update;

/// Le dossier où quelqu'un a posé Unisson.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("unisson-maj-{}-{name}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let folder = Self(folder);
        for (name, content) in [("unisson.exe", "ancien"), ("WebView2Loader.dll", "vue"), ("notes.txt", "à moi")] {
            fs::write(folder.0.join(name), content).unwrap();
        }
        folder
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.0.join(name)).unwrap()
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(&self.0).unwrap().map(|file| file.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[track_caller]
fn reaches(person: &Person, expected: &Update) {
    for _ in 0..1000 {
        if person.core.update() == *expected {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("{expected:?} attendu, {:?} obtenu", person.core.update());
}

fn next() -> Vec<u8> {
    package(&[("unisson.exe", b"nouveau"), ("WebView2Loader.dll", b"vue"), ("LICENSE", b"MIT")])
}

#[test]
fn s_installe_a_cote_puis_range_l_ancienne_version() {
    let (world, github, folder) = (World::new(), Publisher::new(), Folder::new("installe"));
    let program = folder.0.join("unisson.exe");
    let lea = world.install("lea", Some(github.updates(&program, "0.3.0")));
    reaches(&lea, &Update::Latest);

    github.publish("0.3.0", next());
    lea.core.look_for_update();
    std::thread::sleep(Duration::from_millis(300));
    reaches(&lea, &Update::Latest);
    assert_eq!(folder.read("unisson.exe"), "ancien");

    github.publish("0.10.0", next());
    lea.core.look_for_update();
    reaches(&lea, &Update::Ready("0.10.0".into()));
    assert_eq!(
        (folder.read("unisson.exe"), folder.read("LICENSE"), folder.read("notes.txt")),
        ("nouveau".into(), "MIT".into(), "à moi".into())
    );
    assert_eq!(folder.read("unisson.exe.1.ancien"), "ancien", "le programme en marche garde son fichier");
    assert!(!folder.0.join("WebView2Loader.dll.1.ancien").exists(), "un fichier identique ne bouge pas");

    // Une deuxième version avant le redémarrage.
    github.publish("0.10.1", package(&[("unisson.exe", b"encore")]));
    lea.core.look_for_update();
    reaches(&lea, &Update::Ready("0.10.1".into()));
    assert_eq!(folder.read("unisson.exe"), "encore");

    drop(lea);
    let lea = world.install("lea", Some(github.updates(&program, "0.10.1")));
    reaches(&lea, &Update::Latest);
    assert_eq!(folder.names(), ["LICENSE", "WebView2Loader.dll", "notes.txt", "unisson.exe"]);
}

#[test]
fn reste_entiere_quand_le_fichier_est_mauvais() {
    let (world, github) = (World::new(), Publisher::new());
    let cases = [
        ("altere", next(), "0".repeat(64)),
        ("sans-programme", package(&[("LICENSE", b"MIT")]), String::new()),
        ("pas-un-zip", b"autre chose".to_vec(), String::new()),
    ];
    for (name, package, sha256) in cases {
        let folder = Folder::new(name);
        github.publish("0.4.0", package);
        if !sha256.is_empty() {
            github.announce("0.4.0", &sha256);
        }
        let lea = world.install(name, Some(github.updates(&folder.0.join("unisson.exe"), "0.3.0")));
        reaches(&lea, &Update::Failed);
        assert_eq!(folder.read("unisson.exe"), "ancien", "{name}");
        assert_eq!(folder.names(), ["WebView2Loader.dll", "notes.txt", "unisson.exe"], "{name}");
    }
}
