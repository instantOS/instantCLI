//! Preview system for FZF items

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::types::FzfPreview;

pub(super) fn encode(preview: FzfPreview, key: &str) -> (&'static str, String) {
    let (kind, content) = match preview {
        FzfPreview::Text(text) => ("T", text),
        FzfPreview::Command(_) if key.contains('\0') => {
            ("T", "Preview argument contains a NUL character".into())
        }
        FzfPreview::Command(command) => ("C", command),
        FzfPreview::None => ("N", String::new()),
    };
    (kind, STANDARD.encode(content))
}

/// Standard native controls for every selection menu that renders a preview.
pub(super) fn configure_controls(command: &mut std::process::Command, has_preview: bool) {
    if has_preview {
        command.args([
            "--bind=ctrl-/:toggle-preview",
            "--bind=alt-up:preview-up,alt-down:preview-down",
        ]);
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;

    #[test]
    fn preview_shortcuts_are_enabled_only_with_a_preview() {
        for has_preview in [false, true] {
            let mut command = std::process::Command::new("fzf");
            configure_controls(&mut command, has_preview);
            let args = command
                .get_args()
                .map(|arg| arg.to_string_lossy())
                .collect::<Vec<_>>();
            assert_eq!(
                args.iter().any(|arg| arg.contains("toggle-preview")),
                has_preview
            );
            assert_eq!(
                args.iter().any(|arg| arg.contains("preview-up")),
                has_preview
            );
        }
    }
}
