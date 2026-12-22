//! Lists the icons in `icons/`, so that adding one is adding its file.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=icons");
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("icons");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .expect("the icons folder")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".svg"))
        .collect();
    names.sort();
    let mut code = String::from("&[\n");
    for name in &names {
        let path = dir.join(name);
        code += &format!(
            "({:?}, include_bytes!({:?})),\n",
            format!("icons/{name}"),
            path
        );
    }
    code += "]\n";
    let out = Path::new(&env::var("OUT_DIR").expect("set by cargo")).join("icons.rs");
    fs::write(out, code).expect("the list of icons is written");
}
