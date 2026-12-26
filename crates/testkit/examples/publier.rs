//! Sert un zip comme les versions de GitHub : `publier 0.4.0 fichier.zip`. Affiche la variable à donner à l'application.
#![allow(clippy::unwrap_used)]

fn main() {
    let mut arguments = std::env::args().skip(1);
    let (version, file) = (arguments.next().unwrap(), arguments.next().unwrap());
    let github = testkit::Publisher::new();
    github.publish(&version, std::fs::read(file).unwrap());
    println!("UNISSON_RELEASES={}", github.updates(std::path::Path::new(""), "0.0.0").releases);
    std::thread::park();
}
