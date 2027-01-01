//! Architecture pin: the adapter's file inventory and handle confinement.
//!
//! UtmeLab's drift entered as new delegate modules under `operations/`
//! that its path‑based boundary script no longer inspected. This test is
//! the deliberate‑update tripwire for that recreation path: any new,
//! moved, or split source file in this crate fails here until the
//! inventory is consciously updated together with the README decision
//! record. It complements (not replaces) the compile‑time fences:
//! generic surface, exhaustive DTO conversions, facade‑only visibility.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn rust_sources(dir: &Path, base: &Path, out: &mut BTreeSet<String>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n == "target") {
                continue;
            }
            rust_sources(&path, base, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.insert(
                path.strip_prefix(base)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/"),
            );
        }
    }
}

fn read(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(rel);
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn source_inventory_is_pinned() {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = BTreeSet::new();
    rust_sources(&src, &src, &mut found);
    let expected: BTreeSet<String> = [
        "class.rs",
        "dto.rs",
        "lib.rs",
        "platform/mod.rs",
        "platform/sqlite.rs",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(
        found, expected,
        "adapter source inventory changed: a new/split delegate module is \
         how UtmeLab grew operations/. Update this pin only with a \
         recorded architectural decision (see ext/README.md) — value-only \
         conversions belong in dto.rs, ports in platform/, composition \
         in class.rs; domain operations belong in crates/core."
    );
}

#[test]
fn dto_never_touches_the_application_handle() {
    // dto.rs conversions take core *values*. If it ever names the live
    // handle type, it has stopped being a phrasebook and become a
    // potential delegate layer that can sequence core calls.
    let dto = read("dto.rs");
    for pattern in ["app_core::Application", "Arc<Application>", "&Application"] {
        assert!(
            !dto.contains(pattern),
            "dto.rs must stay value-only; it referenced `{pattern}`"
        );
    }
}

#[test]
fn facade_call_sites_are_pinned_one_per_method() {
    // The one hole the Exp‑2c experiment demonstrated: sequencing extra
    // core calls inside an existing method body passes every other
    // fence. Pin the call sites instead — each facade verb is called
    // from exactly one place in the class (the non‑test segment), so a
    // second call site (orchestration seeding, double‑execute, …)
    // fails here until deliberately re‑pinned. The patterns are core
    // facade method names, not file paths, so renames of *files* do not
    // silently vacate this the way UtmeLab's operations.rs rule decayed;
    // renaming the facade verbs themselves changes core + this pin in
    // the same diff.
    let class = read("class.rs");
    let body = class.split("\n#[cfg(test)]\nmod tests").next().unwrap();
    for (pattern, want) in [
        (".execute(", 1usize),
        (".snapshot(", 1),
        (".on(", 1),
        (".off(", 1),
    ] {
        assert_eq!(
            body.matches(pattern).count(),
            want,
            "facade call site `{pattern}` count changed in class.rs; \
             orchestration belongs in core, not in a method body"
        );
    }
}

#[test]
fn composition_happens_once_in_the_class() {
    // Exactly one place constructs the core application: the facade
    // class's `new`, where its platform ports are plugged in. A second
    // construction site is a second composition root (second app).
    fn body(rel: &str) -> String {
        read(rel)
            .split("\n#[cfg(test)]\nmod tests")
            .next()
            .unwrap()
            .to_owned()
    }
    let class = body("class.rs");
    assert_eq!(class.matches("Application::with_store").count(), 1);
    for rel in ["lib.rs", "dto.rs", "platform/mod.rs", "platform/sqlite.rs"] {
        let text = body(rel);
        assert!(
            !text.contains("Application::with_store") && !text.contains("Application::new("),
            "{rel} must not compose the application; that is class.rs's one job"
        );
    }
}
