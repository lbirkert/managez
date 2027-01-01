include!("../../scripts/build_version.rs");

fn main() {
    let manifest_dir =
        std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let root = manifest_dir
        .parent()
        .and_then(std::path::Path::parent)
        .expect("core crate lives in crates/managez-core")
        .to_path_buf();
    emit_build_version_rerun(&root);
    println!(
        "cargo:rustc-env=MANAGEZ_BUILD_VERSION={}",
        compute_build_version(&root)
    );
}
