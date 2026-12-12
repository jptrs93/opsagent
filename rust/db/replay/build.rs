fn main() {
    let include = std::env::var("DEP_SQLITE3_INCLUDE").expect("the headers of the bundled SQLite");
    println!("cargo:rerun-if-changed=vendor/cksumvfs.c");
    cc::Build::new()
        .file("vendor/cksumvfs.c")
        .include(include)
        .define("SQLITE_CKSUMVFS_STATIC", None)
        .warnings(false)
        .compile("cksumvfs");
}
