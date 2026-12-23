//! Compiles the Slint interface and bundles its translations and its icon into the executable.

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations(concat!(env!("CARGO_MANIFEST_DIR"), "/lang"));
    slint_build::compile_with_config("ui/main.slint", config)?;
    println!("cargo::rerun-if-changed=ui/images/navette.ico");
    winresource::WindowsResource::new()
        .set_icon("ui/images/navette.ico")
        .set("ProductName", "Navette")
        .set("FileDescription", "Navette")
        .compile()?;
    Ok(())
}
