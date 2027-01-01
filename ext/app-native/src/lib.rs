//! The NSH adapter crate: what TSX imports from `app-native`.
//!
//! Registration is the sole door: TSX cannot import anything that is
//! not registered in the `#[native_module]` below. The exported surface
//! is frozen and pinned by test — growing it is a deliberate, visible
//! change. Composition (building the core with its platform ports)
//! happens in the facade class; decisions happen in `crates/core`.

mod class;
mod dto;
mod platform;

use nsh_core::prelude::*;

/// The app's NSH face: the facade class TSX drives.
#[native_module("app-native")]
fn native(registry: &mut Registry) {
    registry.class::<class::NativeApp>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exported_surface_is_pinned() {
        let mut registry = Registry::ui_set("app-native");
        native(&mut registry);
        let classes: Vec<_> = registry
            .class_specs()
            .iter()
            .map(|spec| spec.name)
            .collect();
        assert_eq!(
            classes,
            ["NativeApp"],
            "class surface grew; update the pin deliberately"
        );
        let members: Vec<_> = registry.class_specs()[0]
            .members
            .iter()
            .map(|member| member.name)
            .collect();
        assert_eq!(
            members,
            ["new", "initialize", "snapshot", "on", "execute"],
            "a class member was added or renamed; update the pin deliberately"
        );
    }
}
