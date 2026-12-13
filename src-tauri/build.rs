use std::path::Path;

/// Embed every translation file from `src/locales` (shared with the UI) into the binary,
/// so adding a language only needs a new `<code>.json` file.
fn embed_locales() {
    let dir = Path::new("../src/locales");
    println!("cargo:rerun-if-changed=../src/locales");
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .expect("src/locales not found")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    files.sort();
    let mut out = String::from("pub static LOCALE_FILES: &[(&str, &str)] = &[\n");
    for path in files {
        println!("cargo:rerun-if-changed={}", path.display());
        let code = path.file_stem().unwrap().to_string_lossy().to_string();
        let abs = std::fs::canonicalize(&path).unwrap();
        out.push_str(&format!("    ({code:?}, include_str!({:?})),\n", abs.to_string_lossy()));
    }
    out.push_str("];\n");
    let target = Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    std::fs::write(target, out).unwrap();
}

fn main() {
    embed_locales();
    tauri_build::build()
}
