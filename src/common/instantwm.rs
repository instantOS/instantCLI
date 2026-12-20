//! InstantWM control utilities
//!
//! Typed wrappers over instantWM's `instantwmctl` surface. Process plumbing
//! lives in [`crate::common::instantwmctl`]; scratchpad operations live in
//! [`crate::common::compositor::instantwm`].
//!
//! Input settings are addressed by their `[input]` entry identifier.
//! instantWM resolves a device against the *first* entry that has the field
//! set: the device identifier, then `type:<kind>`, then the `*` wildcard — and
//! it picks one whole entry, not one field. A `*` write is therefore dead the
//! moment a `type:` entry exists (instantCLI itself creates those for natural
//! scrolling and button swapping), so the helpers below always take the entry
//! they mean to write.

use anyhow::Result;

use crate::common::instantwmctl;

/// `[input]` entry for devices that have a pointer (mice, trackballs).
pub const POINTER: &str = "type:pointer";
/// Set pointer acceleration speed (`-1.0`..`1.0`) for one `[input]` entry.
pub fn set_pointer_accel(identifier: &str, value: f64) -> Result<()> {
    let value = value.to_string();
    instantwmctl::run([
        "mouse",
        "pointer-accel",
        value.as_str(),
        "--identifier",
        identifier,
    ])
}

pub fn set_scroll_factor(identifier: &str, value: f64) -> Result<()> {
    let value = value.to_string();
    instantwmctl::run([
        "mouse",
        "scroll-factor",
        value.as_str(),
        "--identifier",
        identifier,
    ])
}

/// Read the live numeric preference without rounding it to a slider step.
/// An existing type entry shadows the wildcard even for an unset field.
pub fn pointer_value(field: &str) -> Result<Option<f64>> {
    let values: std::collections::HashMap<String, serde_json::Value> =
        instantwmctl::json(["config", "list", "input"])?;
    Ok(values
        .get(&format!("input.{POINTER}.{field}"))
        .or_else(|| values.get(&format!("input.*.{field}")))
        .and_then(serde_json::Value::as_f64))
}
