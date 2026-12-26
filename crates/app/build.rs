//! Donne son icône et sa version au programme Windows.

fn main() -> std::io::Result<()> {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|system| system == "windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "Unisson")
            .set("FileDescription", "Unisson")
            .compile()?;
    }
    Ok(())
}
