//! Each checkpoint's stamp: a hash of the code its fold is made of (`src/fold_inputs.rs`). Done here so that only the numbers reach the binary, never the source.
#[path = "src/fold_inputs.rs"]
mod fold_inputs;
#[path = "../winres.rs"]
mod winres;
use std::{env, fs, path::Path};

fn write_if_changed(path: &Path, content: &str) {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return;
    }
    fs::write(path, content).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/fold_inputs.rs");
    let mut out = String::new();
    for (name, _, _) in fold_inputs::FOLDS {
        let files = fold_inputs::inputs(name);
        let texts: Vec<String> = files
            .iter()
            .map(|f| {
                println!("cargo:rerun-if-changed=src/{f}");
                fs::read_to_string(Path::new("src").join(f)).unwrap_or_else(|e| panic!("{f}: {e}"))
            })
            .collect();
        out.push_str(&format!("pub const {name}: u64 = {};\n", fold_inputs::stamp(texts.iter().map(String::as_str))));
    }
    write_if_changed(&Path::new(&env::var("OUT_DIR").unwrap()).join("fold_stamps.rs"), &out);
    embed_overprint();
    // Windows: the logo and VERSIONINFO of backplane-hub.exe (and every other binary of this crate)
    winres::embed("backplane-hub.exe", "Backplane hub");
}

fn embed_overprint() {
    let output = env::var("OUT_DIR").unwrap();
    let output = Path::new(&output);
    println!("cargo:rerun-if-env-changed=BACKPLANE_OVERPRINT_DIR");
    let bundle = match env::var_os("BACKPLANE_OVERPRINT_DIR") {
        Some(dir) => {
            let dir = fs::canonicalize(dir).expect("BACKPLANE_OVERPRINT_DIR must point to the built Overprint SDK");
            let mut files = Vec::new();
            for name in ["editor.js", "notices.txt"] {
                let file = dir.join(name);
                println!("cargo:rerun-if-changed={}", file.display());
                files.push(format!("include_bytes!({:?}).as_slice()", file.to_str().unwrap()));
            }
            format!("Some(({}))", files.join(", "))
        }
        None => "None".to_string(),
    };
    fs::write(output.join("overprint_sdk.rs"), bundle).unwrap();
}
