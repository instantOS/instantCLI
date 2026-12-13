//! instantWM owns these preferences. Keep the legacy store for other desktops.
use crate::common::{compositor::CompositorType, instantwmctl};
use anyhow::Result;
use serde_json::{Value, json};
use std::collections::HashMap;

const FIELDS: &[(&str, &str)] = &[
    ("appearance.animations", "animations.enabled"),
    ("appearance.cursor_theme", "cursor.theme"),
    ("desktop.swap_escape", "keyboard.swapescape"),
    ("language.keyboard.instantwm", "keyboard.layouts"),
    ("mouse.natural_scroll", "input.type:pointer.natural_scroll"),
    ("mouse.swap_buttons", "input.type:pointer.left_handed"),
    ("mouse.tap", "input.type:touchpad.tap"),
    ("mouse.accel_profile", "input.type:pointer.accel_profile"),
    ("mouse.scroll_factor", "input.type:pointer.scroll_factor"),
    (
        "desktop.mouse.sensitivity",
        "input.type:pointer.pointer_accel",
    ),
];

pub fn active() -> bool {
    matches!(CompositorType::detect(), CompositorType::InstantWM)
}

pub fn field(key: &str) -> Option<&'static str> {
    FIELDS
        .iter()
        .find(|(k, _)| *k == key)
        .filter(|_| active())
        .map(|(_, field)| *field)
}

fn lookup(values: &HashMap<String, Value>, field: &str) -> Value {
    let mut value = values.get(field);
    if value.is_none()
        && let Some(rest) = field.strip_prefix("input.")
        && let Some((_, name)) = rest.split_once('.')
    {
        value = values.get(&format!("input.*.{name}"));
    }
    match (field, value) {
        (_, Some(Value::String(s))) if s == "enabled" && field.starts_with("input.") => json!(true),
        (_, Some(Value::String(s))) if s == "disabled" && field.starts_with("input.") => {
            json!(false)
        }
        ("input.type:touchpad.tap", None | Some(Value::Null)) => json!(true),
        ("input.type:pointer.pointer_accel", Some(v)) => {
            json!(((v.as_f64().unwrap_or_default() + 1.) * 50.).round() as i64)
        }
        ("input.type:pointer.scroll_factor", Some(v)) => {
            json!((v.as_f64().unwrap_or(1.) * 100.).round() as i64)
        }
        (_, Some(v)) => v.clone(),
        _ => Value::Null,
    }
}

pub fn display_value(field: &str) -> Value {
    read(field).unwrap_or_else(|e| {
        crate::ui::emit(
            crate::ui::Level::Warn,
            "settings.instantwm.read_failed",
            &e.to_string(),
            None,
        );
        Value::Null
    })
}

pub fn read(field: &str) -> Result<Value> {
    let section = field.split('.').next().unwrap();
    let values = instantwmctl::json(["config", "list", section])?;
    Ok(lookup(&values, field))
}

fn assignments(field: &str, value: Value) -> Vec<String> {
    let raw = match (field, value) {
        ("input.type:pointer.pointer_accel", Value::Number(v)) => {
            ((v.as_f64().unwrap_or(50.) / 50. - 1.).clamp(-1., 1.)).to_string()
        }
        ("input.type:pointer.scroll_factor", Value::Number(v)) => {
            (v.as_f64().unwrap_or(100.) / 100.).to_string()
        }
        (f, Value::Bool(b)) if f.starts_with("input.") => {
            if b { "enabled" } else { "disabled" }.into()
        }
        (_, v) => v.to_string(),
    };
    let mut pairs = vec![format!("{field}={raw}")];
    if matches!(
        field,
        "input.type:pointer.natural_scroll"
            | "input.type:pointer.left_handed"
            | "input.type:pointer.accel_profile"
    ) {
        pairs.push(format!(
            "{}={raw}",
            field.replace("type:pointer", "type:touchpad")
        ));
    }
    pairs
}

pub fn save(key: &str, value: impl Into<Value>) -> Result<()> {
    let field = field(key).ok_or_else(|| anyhow::anyhow!("unknown instantWM preference {key}"))?;
    let mut args = vec!["config".to_string(), "set-many".into(), "--persist".into()];
    args.extend(assignments(field, value.into()));
    instantwmctl::run(args)
}

/// The menu dispatches temporary previews. Save only the accepted step and
/// restore the original precision on cancellation or a failed save.
pub fn slide(
    key: &str,
    property: &str,
    show: impl FnOnce() -> Result<crate::menu_utils::DialogOutcome<i64>>,
) -> Result<crate::menu_utils::DialogOutcome<i64>> {
    use crate::menu_utils::DialogOutcome;
    let before = crate::common::instantwm::pointer_value(property)?;
    let result = show().and_then(|outcome| {
        if let DialogOutcome::Submitted(value) = outcome {
            save(key, value)?;
        }
        Ok(outcome)
    });
    if !matches!(result, Ok(DialogOutcome::Submitted(_))) {
        let field = format!("input.type:pointer.{property}");
        match before {
            Some(value) => {
                let value = value.to_string();
                instantwmctl::run(["config", "set", &field, value.as_str()])?;
            }
            // The preview created the only value; dropping it re-exposes the
            // wildcard entry or the default.
            None => instantwmctl::run(["config", "unset", &field, "--persist"])?,
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_values_round_trip() {
        let field = "input.type:pointer.pointer_accel";
        let values = HashMap::from([(field.to_owned(), json!(-0.5))]);
        assert_eq!(
            assignments(field, lookup(&values, field)),
            ["input.type:pointer.pointer_accel=-0.5"]
        );
        assert_eq!(lookup(&HashMap::new(), "input.type:touchpad.tap"), true);
    }
}
