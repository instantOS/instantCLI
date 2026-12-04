use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::menu_utils::{
    ConfirmResult, FilePickerScope, FzfWrapper, PathInputBuilder, PathInputSelection,
    SuggestionProducer,
};
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;

pub(super) struct FileSelectionPrompt {
    pub header: String,
    pub picker_hint: String,
    pub manual_option_label: String,
    pub picker_option_label: String,
    pub start_dir: Option<PathBuf>,
    pub start_path: Option<PathBuf>,
    pub suggested_paths: Vec<PathBuf>,
    pub display_root: Option<PathBuf>,
    pub suggestion_heading: Option<String>,
    pub streaming_suggestions: Option<SuggestionProducer>,
}

impl FileSelectionPrompt {
    pub(super) fn game_file(header: String, picker_hint: String) -> Self {
        Self {
            header,
            picker_hint,
            manual_option_label: format!(
                "{} Type game file path",
                format_icon_colored(NerdFont::Edit, colors::BLUE)
            ),
            picker_option_label: format!(
                "{} Browse for game file",
                format_icon_colored(NerdFont::FolderOpen, colors::TEAL)
            ),
            start_dir: None,
            start_path: None,
            suggested_paths: Vec::new(),
            display_root: None,
            suggestion_heading: None,
            streaming_suggestions: None,
        }
    }

    pub(super) fn new(
        header: String,
        picker_hint: String,
        manual_option_label: String,
        picker_option_label: String,
    ) -> Self {
        Self {
            header,
            picker_hint,
            manual_option_label,
            picker_option_label,
            start_dir: None,
            start_path: None,
            suggested_paths: Vec::new(),
            display_root: None,
            suggestion_heading: None,
            streaming_suggestions: None,
        }
    }

    pub(super) fn start_dir<P: Into<PathBuf>>(mut self, path: P) -> Self {
        self.start_dir = Some(path.into());
        self
    }

    pub(super) fn start_path<P: Into<PathBuf>>(mut self, path: P) -> Self {
        self.start_path = Some(path.into());
        self
    }

    pub(super) fn suggested_paths<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        self.suggested_paths = paths.into_iter().map(Into::into).collect();
        self
    }

    pub(super) fn display_root<P: Into<PathBuf>>(mut self, root: P) -> Self {
        self.display_root = Some(root.into());
        self
    }

    pub(super) fn suggestion_heading<S: Into<String>>(mut self, heading: S) -> Self {
        self.suggestion_heading = Some(heading.into());
        self
    }

    pub(super) fn streaming_suggestions(mut self, producer: SuggestionProducer) -> Self {
        self.streaming_suggestions = Some(producer);
        self
    }
}

pub(super) fn select_file_with_validation<F>(
    prompt: FileSelectionPrompt,
    validate: F,
) -> Result<Option<PathBuf>>
where
    F: Fn(&Path) -> Result<(), String>,
{
    let mut retry_paths: Vec<PathBuf> = Vec::new();

    loop {
        let mut suggested_paths = prompt.suggested_paths.clone();
        for path in &retry_paths {
            push_path_if_absent(&mut suggested_paths, path.clone());
        }

        let mut builder = PathInputBuilder::new()
            .header(prompt.header.clone())
            .scope(FilePickerScope::Files)
            .picker_hint(prompt.picker_hint.clone())
            .manual_option_label(prompt.manual_option_label.clone())
            .picker_option_label(prompt.picker_option_label.clone())
            .suggested_paths(suggested_paths);

        if let Some(start_dir) = &prompt.start_dir {
            builder = builder.start_dir(start_dir.clone());
        }

        if let Some(start_path) = &prompt.start_path {
            builder = builder.start_path(start_path.clone());
        }

        if let Some(display_root) = &prompt.display_root {
            builder = builder.display_root(display_root.clone());
        }

        if let Some(heading) = &prompt.suggestion_heading {
            builder = builder.suggestion_heading(heading.clone());
        }

        if let Some(producer) = &prompt.streaming_suggestions {
            builder = builder.streaming_suggestions(producer.clone());
        }

        let selection = builder.choose()?;

        match selection {
            PathInputSelection::Manual(input) => {
                let path = PathBuf::from(shellexpand::tilde(&input).into_owned());
                if validate_or_retry(&path, &validate, &mut retry_paths)? {
                    return Ok(Some(path));
                }
            }
            PathInputSelection::Picker(path) => {
                if validate_or_retry(&path, &validate, &mut retry_paths)? {
                    return Ok(Some(path));
                }
            }
            PathInputSelection::WinePrefix(_) => return Ok(None),
            PathInputSelection::Cancelled => return Ok(None),
        }
    }
}

fn validate_or_retry<F>(path: &Path, validate: &F, retry_paths: &mut Vec<PathBuf>) -> Result<bool>
where
    F: Fn(&Path) -> Result<(), String>,
{
    if let Err(e) = validate(path) {
        push_path_if_absent(retry_paths, path.to_path_buf());

        FzfWrapper::message(&format!("{} {}", char::from(NerdFont::CrossCircle), e))?;
        return Ok(false);
    }

    Ok(true)
}

fn push_path_if_absent(paths: &mut Vec<PathBuf>, path: PathBuf) {
    if !paths.iter().any(|existing| existing == &path) {
        paths.push(path);
    }
}

pub(super) fn ask_fullscreen() -> Result<Option<bool>> {
    match FzfWrapper::confirm(&format!(
        "{} Run in fullscreen mode?",
        char::from(NerdFont::Fullscreen)
    ))? {
        ConfirmResult::Yes => Ok(Some(true)),
        ConfirmResult::No => Ok(Some(false)),
        ConfirmResult::Cancelled => Ok(None),
    }
}

pub(super) fn select_appimage_manually(product_name: &str) -> Result<Option<PathBuf>> {
    select_file_with_validation(
        FileSelectionPrompt::new(
            format!("Select {product_name} AppImage"),
            format!("Select the {product_name} AppImage file"),
            format!(
                "{} Type AppImage path",
                format_icon_colored(NerdFont::Edit, colors::BLUE)
            ),
            format!(
                "{} Browse for AppImage",
                format_icon_colored(NerdFont::FolderOpen, colors::TEAL)
            ),
        ),
        |path| super::validation::validate_game_file(path, product_name, &["appimage"]),
    )
}

pub(super) fn confirm_command(command: &impl std::fmt::Display) -> Result<bool> {
    let message = format!(
        "{} Generated Launch Command:\n\n{}\n\nUse this command?",
        char::from(NerdFont::Rocket),
        command
    );

    match FzfWrapper::confirm(&message)? {
        ConfirmResult::Yes => Ok(true),
        _ => Ok(false),
    }
}

pub(super) fn confirm_value<T>(value: T) -> Result<Option<T>>
where
    T: std::fmt::Display,
{
    if confirm_command(&value)? {
        Ok(Some(value))
    } else {
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::menu_utils::MockQueue;

    #[test]
    fn validated_file_prompt_retries_after_invalid_picker_selection() {
        let temp = tempfile::tempdir().unwrap();
        let invalid = temp.path().join("notes.txt");
        let valid = temp.path().join("Game.exe");
        std::fs::write(&invalid, b"not an executable").unwrap();
        std::fs::write(&valid, b"windows executable").unwrap();

        let _guard = MockQueue::new()
            .select_index(1)
            .file_picker(invalid.to_string_lossy())
            .message_ack()
            // The retry suggestion adds a separator before the actions.
            .select_index(3)
            .file_picker(valid.to_string_lossy())
            .guard();

        let selection = select_file_with_validation(
            FileSelectionPrompt::game_file("Select game".to_string(), "Pick file".to_string()),
            |path| {
                if path.extension().and_then(|ext| ext.to_str()) == Some("exe") {
                    Ok(())
                } else {
                    Err("expected .exe".to_string())
                }
            },
        )
        .unwrap();

        assert_eq!(selection, Some(valid));
    }

    #[test]
    fn validated_file_prompt_retries_after_invalid_manual_selection() {
        let temp = tempfile::tempdir().unwrap();
        let invalid = temp.path().join("notes.txt");
        let valid = temp.path().join("Game.exe");
        std::fs::write(&invalid, b"not an executable").unwrap();
        std::fs::write(&valid, b"windows executable").unwrap();

        let _guard = MockQueue::new()
            .select_index(0)
            .input_string(invalid.to_string_lossy())
            .message_ack()
            // The retry suggestion adds a separator before the actions.
            .select_index(3)
            .file_picker(valid.to_string_lossy())
            .guard();

        let selection = select_file_with_validation(
            FileSelectionPrompt::game_file("Select game".to_string(), "Pick file".to_string()),
            |path| {
                if path.extension().and_then(|ext| ext.to_str()) == Some("exe") {
                    Ok(())
                } else {
                    Err("expected .exe".to_string())
                }
            },
        )
        .unwrap();

        assert_eq!(selection, Some(valid));
    }
}
