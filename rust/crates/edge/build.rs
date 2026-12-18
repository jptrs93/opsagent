//! Writes the table of the browser build the binary holds. A release build
//! names the directory in `OPENDEPLOY_WEB_DIR`. A build that names none
//! holds no file, and its primary serves a directory. A `.br` or `.gz` file
//! beside a file is the compressed form of that file.
use std::{
    env, fs,
    path::{Path, PathBuf},
};

fn collect(root: &Path, dir: &Path, files: &mut Vec<(String, PathBuf)>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(root, &path, files);
        } else {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_str()
                .unwrap()
                .to_owned();
            files.push((name, path));
        }
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=OPENDEPLOY_WEB_DIR");
    let mut files = Vec::new();
    if let Some(dir) = env::var_os("OPENDEPLOY_WEB_DIR") {
        let dir = fs::canonicalize(dir).expect("OPENDEPLOY_WEB_DIR names a directory");
        println!("cargo:rerun-if-changed={}", dir.display());
        collect(&dir, &dir, &mut files);
        assert!(
            files.iter().any(|(name, _)| name == "index.html"),
            "OPENDEPLOY_WEB_DIR holds no index.html"
        );
    }
    files.sort();
    let held = |name: &str| files.iter().find(|(held, _)| held == name);
    let form = |name: &str, suffix: &str| {
        held(&format!("{name}{suffix}")).map_or("None".to_owned(), |(_, path)| {
            format!("Some(include_bytes!({path:?}))")
        })
    };
    let mut table = String::from("&[\n");
    for (name, path) in &files {
        let compressed = [".br", ".gz"]
            .iter()
            .any(|suffix| name.strip_suffix(suffix).is_some_and(|v| held(v).is_some()));
        if compressed {
            continue;
        }
        table += &format!(
            "    Held {{ name: {name:?}, plain: include_bytes!({path:?}), brotli: {}, gzip: {} }},\n",
            form(name, ".br"),
            form(name, ".gz"),
        );
    }
    table += "]\n";
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("web.rs");
    fs::write(out, table).unwrap();
}
