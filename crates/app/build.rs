//! Puts the icon, the name, and the version into the exe.

const MANIFEST: &str = include_str!("Cargo.toml");

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=icon/app.ico");
    println!("cargo::rerun-if-changed=Cargo.toml");
    if std::env::var("CARGO_CFG_TARGET_OS")? == "windows" {
        // Cargo tells the name of the exe to the app itself but not to this script.
        let name = MANIFEST
            .split_once("[[bin]]\nname = \"")
            .and_then(|(_, rest)| rest.split('"').next())
            .ok_or("Cargo.toml has no [[bin]] name")?;
        winresource::WindowsResource::new()
            .set_icon("icon/app.ico")
            .set("ProductName", name)
            .set("FileDescription", name)
            .set("OriginalFilename", &format!("{name}.exe"))
            .compile()?;
    }
    Ok(())
}
