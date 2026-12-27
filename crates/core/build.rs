//! Compile le traitement du son en WebAssembly : c'est la forme qu'accepte le fil audio du navigateur.
//! Il faut une fois `rustup target add wasm32-unknown-unknown`.

use std::path::Path;
use std::process::Command;

fn main() {
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sound/src");
    println!("cargo::rerun-if-changed={}", sources.display());
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("fixé par cargo")).join("sound.wasm");
    // La caisse n'a aucune dépendance : le compilateur suffit, sans relancer cargo.
    let status = Command::new(std::env::var_os("RUSTC").expect("fixé par cargo"))
        .args(["--edition", "2024", "--crate-name", "unisson_sound", "--crate-type", "cdylib"])
        .args(["--target", "wasm32-unknown-unknown"])
        .args(["-C", "opt-level=3", "-C", "panic=abort", "-C", "lto=fat", "-C", "strip=symbols"])
        .arg(sources.join("lib.rs"))
        .arg("-o")
        .arg(&out)
        .status();
    assert!(
        status.is_ok_and(|status| status.success()),
        "le traitement du son ne se compile pas : `rustup target add wasm32-unknown-unknown` manque peut-être"
    );
}
