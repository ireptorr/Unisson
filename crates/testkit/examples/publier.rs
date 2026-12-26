//! Sert une version signée par le faux GitHub : `publier 0.4.0 fichier.zip`. Affiche les variables à donner à l'application.
#![allow(clippy::unwrap_used)]

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (version, file) = (arguments.next().unwrap(), arguments.next().unwrap());
    let github = testkit::Publisher::new();
    github.publish(&version, std::fs::read(file).unwrap(), |_, _| {});
    let updates = github.updates(std::path::Path::new(""), "0.0.0");
    println!("UNISSON_UPDATES={} UNISSON_UPDATE_KEYS={}", updates.server, updates.keys);
    std::thread::park();
}
