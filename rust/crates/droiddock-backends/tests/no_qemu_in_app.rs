//! The architecture rule, checked instead of promised: the window crate must not depend on
//! any engine crate. If someone adds `droiddock-qemu` to the app's manifest, this fails.

use std::path::Path;

fn manifest(crate_dir: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(crate_dir)
        .join("Cargo.toml");
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn the_window_does_not_depend_on_an_engine_crate() {
    let app = manifest("crates/droiddock-app");
    for forbidden in ["droiddock-qemu", "droiddock-native", "qemu"] {
        assert!(
            !app.contains(forbidden),
            "droiddock-app/Cargo.toml mentions {forbidden}; the window must only know the trait"
        );
    }
}

#[test]
fn the_window_depends_on_the_trait_crate() {
    assert!(manifest("crates/droiddock-app").contains("droiddock-core"));
}

#[test]
fn the_trait_crate_mentions_no_emulator() {
    let core = manifest("crates/droiddock-core");
    assert!(!core.contains("droiddock-qemu"));
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../droiddock-core/src");
    let mut offenders = Vec::new();
    for entry in std::fs::read_dir(&src).expect("core src") {
        let path = entry.expect("entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("read");
        // The core may talk about the bundled emulator in prose; it must not name the backend crate.
        if text.contains("droiddock_qemu") {
            offenders.push(path.display().to_string());
        }
    }
    assert!(offenders.is_empty(), "core source names the backend crate: {offenders:?}");
}
