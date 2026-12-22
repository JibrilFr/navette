//! Compiles the Slint interface and bundles its translations into the executable.

use std::error::Error;

fn main() -> Result<(), Box<dyn Error>> {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations(concat!(env!("CARGO_MANIFEST_DIR"), "/lang"));
    slint_build::compile_with_config("ui/main.slint", config)?;
    Ok(())
}
