//! This package builds into its own `target/`, whatever an outer Cargo config says. A shared
//! target folder lets worktrees overwrite each other's `target/debug/ontology-anything`, and
//! `CARGO_BIN_EXE_*` tests then run another branch's binary. `.cargo/config.toml` prevents it.
//! The outer config here is one in `CARGO_HOME`: like a parent folder's, it loses only to the
//! project's own config.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::TempDir;

const CHECKOUT: &str = env!("CARGO_MANIFEST_DIR");

/// A `CARGO_HOME` whose config sends every build to `<home>/shared-target`.
fn sharing_cargo_home() -> TempDir {
    let home = tempfile::tempdir().unwrap();
    let shared = home.path().join("shared-target");
    // A literal TOML string, so Windows backslashes stay as they are.
    let config = format!("[build]\ntarget-dir = '{}'\n", shared.display());
    fs::write(home.path().join("config.toml"), config).unwrap();
    home
}

/// A minimal package with no Cargo config of its own.
fn package() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"pkg\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
    )
    .unwrap();
    fs::create_dir(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    dir
}

/// The target folder Cargo picks when it runs in `dir`.
fn target_dir(dir: &Path, cargo_home: &Path) -> PathBuf {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args([
            "metadata",
            "--no-deps",
            "--format-version",
            "1",
            "--offline",
        ])
        .current_dir(dir)
        .env("CARGO_HOME", cargo_home)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET_DIR")
        .output()
        .expect("cargo runs");
    assert!(
        out.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let meta: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    PathBuf::from(meta["target_directory"].as_str().unwrap())
}

/// `target` is `<parent>/<name>`. Only the parent is resolved: the target folder may not exist yet.
fn assert_target(target: &Path, parent: &Path, name: &str) {
    assert_eq!(target.file_name().unwrap(), name, "{}", target.display());
    assert_eq!(
        target.parent().unwrap().canonicalize().unwrap(),
        parent.canonicalize().unwrap()
    );
}

/// Control: without a config of its own, a package does follow the outer one.
#[test]
fn an_outer_config_moves_an_unpinned_package() {
    let (home, pkg) = (sharing_cargo_home(), package());
    let target = target_dir(pkg.path(), home.path());
    assert_target(&target, home.path(), "shared-target");
}

#[test]
fn this_repository_config_keeps_a_package_in_its_own_target() {
    let (home, pkg) = (sharing_cargo_home(), package());
    fs::create_dir(pkg.path().join(".cargo")).unwrap();
    fs::copy(
        Path::new(CHECKOUT).join(".cargo/config.toml"),
        pkg.path().join(".cargo/config.toml"),
    )
    .expect(".cargo/config.toml pins the target folder");
    let target = target_dir(pkg.path(), home.path());
    assert_target(&target, pkg.path(), "target");
}

#[test]
fn this_checkout_builds_into_its_own_target() {
    let home = sharing_cargo_home();
    let target = target_dir(Path::new(CHECKOUT), home.path());
    assert_target(&target, Path::new(CHECKOUT), "target");
}
