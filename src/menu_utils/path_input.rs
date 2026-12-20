use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use anyhow::Result;
use unicode_width::UnicodeWidthChar;

use super::file_picker::{FilePickerBuilder, FilePickerScope};
use super::fzf::{FzfSelectable, FzfWrapper, Header, HeaderBuilder, styled_separator_label};
use crate::common::TildePath;
use crate::preview::{PreviewId, preview_command};
use crate::ui::catppuccin::{colors, format_bold, format_icon_colored, format_with_color};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::{FzfPreview, PreviewBuilder};
use crate::ui::text::display_width;

/// Producer that discovers suggestion paths while the menu is open.
pub type SuggestionProducer = Arc<dyn Fn(SuggestionSink) + Send + Sync>;

/// Label shown above the manual and picker actions.
const ACTIONS_SEPARATOR_LABEL: &str = "Other options";

/// Maximum width of a suggestion path shown in the menu. Longer paths keep
/// their trailing components so the executable name stays visible.
const MAX_SUGGESTION_PATH_WIDTH: usize = 80;

#[derive(Debug, Clone)]
enum PathInputChoice {
    Manual,
    Picker,
    WinePrefix,
    Suggestion(PathBuf),
    Separator(String),
}

#[derive(Clone)]
struct PathInputOption {
    label: String,
    choice: PathInputChoice,
    custom_preview: Option<FzfPreview>,
}

impl PathInputOption {
    fn new(label: String, choice: PathInputChoice) -> Self {
        Self {
            label,
            choice,
            custom_preview: None,
        }
    }

    fn new_with_preview(label: String, choice: PathInputChoice, preview: FzfPreview) -> Self {
        Self {
            label,
            choice,
            custom_preview: Some(preview),
        }
    }

    fn separator(label: impl Into<String>) -> Self {
        Self {
            label: String::new(),
            choice: PathInputChoice::Separator(label.into()),
            custom_preview: None,
        }
    }
}

impl FzfSelectable for PathInputOption {
    fn fzf_display_text(&self) -> String {
        match &self.choice {
            PathInputChoice::Separator(label) => styled_separator_label(label),
            _ => self.label.clone(),
        }
    }

    fn fzf_key(&self) -> String {
        match &self.choice {
            PathInputChoice::Suggestion(path) => path.to_string_lossy().to_string(),
            PathInputChoice::Manual => "__path_input_manual".to_string(),
            PathInputChoice::Picker => "__path_input_picker".to_string(),
            PathInputChoice::WinePrefix => "__path_input_wine_prefix".to_string(),
            PathInputChoice::Separator(label) => format!("__path_input_separator__{label}"),
        }
    }

    fn fzf_preview(&self) -> FzfPreview {
        if let Some(preview) = &self.custom_preview {
            return preview.clone();
        }
        match &self.choice {
            PathInputChoice::Manual => preview_manual(),
            PathInputChoice::Picker => preview_picker(),
            PathInputChoice::WinePrefix => preview_wine_prefix(),
            PathInputChoice::Suggestion(path) => preview_suggestion(path),
            PathInputChoice::Separator(_) => FzfPreview::None,
        }
    }

    fn fzf_is_selectable(&self) -> bool {
        !matches!(self.choice, PathInputChoice::Separator(_))
    }
}

#[derive(Clone)]
pub struct PathInputBuilder {
    header: Header,
    manual_prompt: String,
    scope: FilePickerScope,
    start_dir: Option<PathBuf>,
    start_path: Option<PathBuf>,
    picker_hint: Option<String>,
    manual_option_label: String,
    picker_option_label: String,
    wine_prefix_option_label: Option<String>,
    suggested_paths: Vec<PathBuf>,
    display_root: Option<PathBuf>,
    suggestion_heading: String,
    streaming_suggestions: Option<SuggestionProducer>,
}

impl PathInputBuilder {
    pub fn new() -> Self {
        let manual_icon = char::from(NerdFont::Edit);
        Self {
            header: HeaderBuilder::new(NerdFont::Folder, "Choose the path you want to use").build(),
            manual_prompt: format!("{manual_icon} Enter the path:"),
            scope: FilePickerScope::FilesAndDirectories,
            start_dir: dirs::home_dir(),
            start_path: None,
            picker_hint: None,
            manual_option_label: format!(
                "{} Enter a specific path",
                format_icon_colored(NerdFont::Edit, colors::BLUE)
            ),
            picker_option_label: format!(
                "{} Browse with the picker",
                format_icon_colored(NerdFont::FolderOpen, colors::TEAL)
            ),
            wine_prefix_option_label: None,
            suggested_paths: Vec::new(),
            display_root: None,
            suggestion_heading: "Suggestions".to_string(),
            streaming_suggestions: None,
        }
    }

    pub fn header<H: Into<Header>>(mut self, header: H) -> Self {
        self.header = header.into();
        self
    }

    pub fn manual_prompt<S: Into<String>>(mut self, prompt: S) -> Self {
        self.manual_prompt = prompt.into();
        self
    }

    pub fn scope(mut self, scope: FilePickerScope) -> Self {
        self.scope = scope;
        self
    }

    pub fn start_dir<P: Into<PathBuf>>(mut self, dir: P) -> Self {
        self.start_dir = Some(dir.into());
        self
    }

    pub fn start_path<P: Into<PathBuf>>(mut self, path: P) -> Self {
        self.start_path = Some(path.into());
        self
    }

    pub fn picker_hint<S: Into<String>>(mut self, hint: S) -> Self {
        self.picker_hint = Some(hint.into());
        self
    }

    pub fn manual_option_label<S: Into<String>>(mut self, label: S) -> Self {
        self.manual_option_label = label.into();
        self
    }

    pub fn picker_option_label<S: Into<String>>(mut self, label: S) -> Self {
        self.picker_option_label = label.into();
        self
    }

    pub fn wine_prefix_option_label<S: Into<String>>(mut self, label: S) -> Self {
        self.wine_prefix_option_label = Some(label.into());
        self
    }

    pub fn suggested_paths<I, P>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = P>,
        P: Into<PathBuf>,
    {
        self.suggested_paths = paths.into_iter().map(Into::into).collect();
        self
    }

    /// Display suggestions inside `root` relative to it instead of showing the
    /// full absolute path. This keeps the meaningful file name visible in
    /// narrow menus, e.g. for executables inside a Wine prefix.
    pub fn display_root<P: Into<PathBuf>>(mut self, root: P) -> Self {
        self.display_root = Some(root.into());
        self
    }

    /// Heading shown above streamed suggestions while the menu is open.
    pub fn suggestion_heading<S: Into<String>>(mut self, heading: S) -> Self {
        self.suggestion_heading = heading.into();
        self
    }

    /// Register a producer that pushes additional suggestion paths while the
    /// menu is open.
    ///
    /// The menu renders immediately; suggestions appear as the producer
    /// discovers them, without blocking on filesystem scans.
    pub fn streaming_suggestions(mut self, producer: SuggestionProducer) -> Self {
        self.streaming_suggestions = Some(producer);
        self
    }

    fn wine_prefix_enabled(&self) -> bool {
        self.wine_prefix_option_label.is_some()
    }

    fn wine_prefix_label(&self) -> String {
        self.wine_prefix_option_label.clone().unwrap_or_else(|| {
            format!(
                "{} Select a Wine prefix",
                format_icon_colored(NerdFont::Wine, colors::MAUVE)
            )
        })
    }

    fn run_picker(&self) -> Result<Option<PathBuf>> {
        let mut picker = FilePickerBuilder::new().scope(self.scope);

        if let Some(dir) = &self.start_dir {
            picker = picker.start_dir(dir.clone());
        }

        if let Some(path) = &self.start_path {
            picker = picker.start_path(path.clone());
        }

        if let Some(hint) = &self.picker_hint {
            picker = picker.hint(hint.clone());
        }

        match picker.pick_one() {
            Ok(crate::menu_utils::DialogOutcome::Submitted(path)) => Ok(Some(path)),
            Ok(crate::menu_utils::DialogOutcome::Cancelled) => Ok(None),
            Err(err) => {
                eprintln!("Failed to launch file picker: {err:#}");
                Ok(None) // Signal to retry by returning None
            }
        }
    }

    fn run_picker_at(&self, path: &Path) -> Result<Option<PathBuf>> {
        let mut picker = FilePickerBuilder::new().scope(self.scope);

        if path.is_dir() {
            picker = picker.start_dir(path.to_path_buf());
        } else {
            picker = picker.start_path(path.to_path_buf());

            if let Some(parent) = path.parent() {
                picker = picker.start_dir(parent.to_path_buf());
            }
        }

        if let Some(hint) = &self.picker_hint {
            picker = picker.hint(hint.clone());
        }

        match picker.pick_one() {
            Ok(crate::menu_utils::DialogOutcome::Submitted(path)) => Ok(Some(path)),
            Ok(crate::menu_utils::DialogOutcome::Cancelled) => Ok(None),
            Err(err) => {
                eprintln!("Failed to launch file picker: {err:#}");
                Ok(None)
            }
        }
    }

    fn suggestion_options(&self) -> Vec<PathInputOption> {
        let mut options = Vec::new();
        let mut seen = std::collections::HashSet::new();

        for path in &self.suggested_paths {
            let (_, key) = normalize_suggested_path(path);
            if !seen.insert(key) {
                continue;
            }

            options.push(suggestion_option(path, self.display_root.as_deref()));
        }

        options
    }

    fn action_options(&self) -> Vec<PathInputOption> {
        let mut options = vec![
            PathInputOption::new(self.manual_option_label.clone(), PathInputChoice::Manual),
            PathInputOption::new(self.picker_option_label.clone(), PathInputChoice::Picker),
        ];

        // Only add wine prefix option if explicitly configured
        if self.wine_prefix_enabled() {
            options.push(PathInputOption::new(
                self.wine_prefix_label(),
                PathInputChoice::WinePrefix,
            ));
        }

        options
    }

    fn build_options(&self) -> Vec<PathInputOption> {
        let mut options = self.suggestion_options();
        if !options.is_empty() {
            options.push(PathInputOption::separator(ACTIONS_SEPARATOR_LABEL));
        }
        options.extend(self.action_options());
        options
    }

    fn build_streaming_options(&self) -> Vec<PathInputOption> {
        // The heading makes fzf enable separator-aware navigation and gives
        // the streamed results a stable section. Actions are appended after
        // the producer finishes so suggestions stay grouped ahead of them.
        let mut options = vec![PathInputOption::separator(&self.suggestion_heading)];
        options.extend(self.suggestion_options());
        options
    }

    fn should_open_picker_for_suggestion(&self, path: &Path) -> bool {
        self.scope == FilePickerScope::Files && path.is_dir()
    }

    fn prompt_manual_path(&self) -> Result<ManualPathOutcome> {
        match FzfWrapper::builder()
            .prompt(&self.manual_prompt)
            .input()
            .input_dialog()?
        {
            crate::menu_utils::DialogOutcome::Submitted(input) => {
                let trimmed = input.trim().to_string();
                if trimmed.is_empty() {
                    println!(
                        "{} No path entered. Please choose a path.",
                        char::from(NerdFont::Warning)
                    );
                    return Ok(ManualPathOutcome::Retry);
                }

                Ok(ManualPathOutcome::Submitted(trimmed))
            }
            crate::menu_utils::DialogOutcome::Cancelled => Ok(ManualPathOutcome::Cancelled),
        }
    }

    pub fn choose(self) -> Result<PathInputSelection> {
        let options = if self.streaming_suggestions.is_some() {
            self.build_streaming_options()
        } else {
            self.build_options()
        };

        loop {
            let selection = match &self.streaming_suggestions {
                Some(producer) => {
                    self.select_with_streaming_suggestions(&options, Arc::clone(producer))?
                }
                None => FzfWrapper::builder()
                    .header(self.header.clone())
                    .items(options.clone())
                    .select_one()?,
            };

            match selection {
                crate::menu_utils::DialogOutcome::Submitted(option) => match option.choice {
                    PathInputChoice::Manual => match self.prompt_manual_path()? {
                        ManualPathOutcome::Submitted(input) => {
                            return Ok(PathInputSelection::Manual(input));
                        }
                        ManualPathOutcome::Retry => continue,
                        ManualPathOutcome::Cancelled => {
                            continue;
                        }
                    },
                    PathInputChoice::Picker => {
                        match self.run_picker()? {
                            Some(path) => return Ok(PathInputSelection::Picker(path)),
                            None => continue, // Error occurred, retry
                        }
                    }
                    PathInputChoice::WinePrefix => {
                        match self.run_picker()? {
                            Some(path) => return Ok(PathInputSelection::WinePrefix(path)),
                            None => continue, // Error occurred, retry
                        }
                    }
                    PathInputChoice::Suggestion(path) => {
                        if self.should_open_picker_for_suggestion(&path) {
                            match self.run_picker_at(&path)? {
                                Some(selected) => return Ok(PathInputSelection::Picker(selected)),
                                None => continue,
                            }
                        }

                        return Ok(PathInputSelection::Picker(path));
                    }
                    PathInputChoice::Separator(_) => continue,
                },
                crate::menu_utils::DialogOutcome::Cancelled => {
                    return Ok(PathInputSelection::Cancelled);
                }
            }
        }
    }

    /// Open the menu with `options` shown immediately, then stream further
    /// suggestions in from `producer` as they are discovered.
    fn select_with_streaming_suggestions(
        &self,
        options: &[PathInputOption],
        producer: SuggestionProducer,
    ) -> Result<crate::menu_utils::DialogOutcome<PathInputOption>> {
        let (tx, rx) = crossbeam_channel::unbounded();
        let sink = SuggestionSink {
            tx: tx.clone(),
            display_root: self.display_root.clone(),
        };
        let actions = self.action_options();
        thread::spawn(move || {
            producer(sink);
            let _ = tx.send(PathInputOption::separator(ACTIONS_SEPARATOR_LABEL));
            for option in actions {
                let _ = tx.send(option);
            }
        });

        // Jump to the first streamed suggestion once fzf finished loading its
        // input; before that the cursor rests at the top of the list.
        FzfWrapper::builder()
            .header(self.header.clone())
            .args([
                "--bind".to_string(),
                format!("load:pos({})", options.len() + 1),
            ])
            .stream(rx)
            .initial_items(options.to_vec())
            .select_one()
    }
}

impl Default for PathInputBuilder {
    fn default() -> Self {
        Self::new()
    }
}

enum ManualPathOutcome {
    Submitted(String),
    Retry,
    Cancelled,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PathInputSelection {
    Manual(String),
    Picker(PathBuf),
    WinePrefix(PathBuf),
    Cancelled,
}

fn normalize_suggested_path(path: &Path) -> (PathBuf, String) {
    if let Ok(canonical) = path.canonicalize()
        && canonical.exists()
    {
        let key = canonical.to_string_lossy().to_string();
        return (canonical, key);
    }

    (path.to_path_buf(), path.to_string_lossy().to_string())
}

/// Build a selectable suggestion entry for `path`.
fn suggestion_option(path: &Path, display_root: Option<&Path>) -> PathInputOption {
    let (path, _) = normalize_suggested_path(path);
    let preview = preview_suggestion(&path);
    PathInputOption::new_with_preview(
        format_suggested_label(&path, display_root),
        PathInputChoice::Suggestion(path),
        preview,
    )
}

/// Handle producers use to push suggestion paths into an open menu.
///
/// Pushes are best-effort: once the menu has closed, pushes are silently
/// dropped so producers stop as soon as they notice.
#[derive(Clone)]
pub struct SuggestionSink {
    tx: crossbeam_channel::Sender<PathInputOption>,
    display_root: Option<PathBuf>,
}

impl SuggestionSink {
    /// Suggest `path` as a selectable entry in the open menu.
    pub fn push(&self, path: PathBuf) {
        let _ = self
            .tx
            .send(suggestion_option(&path, self.display_root.as_deref()));
    }

    /// Insert a visual section separator between groups of suggestions.
    pub fn push_separator(&self, label: impl Into<String>) {
        let _ = self.tx.send(PathInputOption::separator(label));
    }
}

fn format_suggested_label(path: &Path, display_root: Option<&Path>) -> String {
    let (icon, icon_color) = suggestion_style(path);
    let (display, inside_root) = display_path(path, display_root);
    format!(
        "{} {}",
        format_icon_colored(icon, icon_color),
        style_display_path(&display, inside_root)
    )
}

fn suggestion_style(path: &Path) -> (NerdFont, &'static str) {
    if path.is_dir() {
        return (NerdFont::Folder, colors::MAUVE);
    }
    if is_windows_executable(path) {
        return (NerdFont::Windows, colors::BLUE);
    }
    (NerdFont::File, colors::SUBTEXT0)
}

fn is_windows_executable(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "exe" | "msi" | "bat"
            )
        })
}

/// Render a suggestion path relative to the display root when possible.
/// Paths outside the root fall back to a tilde-compressed absolute path.
fn display_path(path: &Path, display_root: Option<&Path>) -> (String, bool) {
    if let Some(root) = display_root
        && let Some(relative) = strip_display_root(path, root)
    {
        return (
            shorten_path(&relative.to_string_lossy(), MAX_SUGGESTION_PATH_WIDTH),
            true,
        );
    }

    let display = TildePath::new(path.to_path_buf()).display_string();
    (shorten_path(&display, MAX_SUGGESTION_PATH_WIDTH), false)
}

fn strip_display_root(path: &Path, root: &Path) -> Option<PathBuf> {
    let mut paths = vec![path.to_path_buf()];
    if let Ok(canonical) = path.canonicalize() {
        paths.push(canonical);
    }

    let mut roots = vec![root.to_path_buf()];
    if let Ok(canonical) = root.canonicalize() {
        roots.push(canonical);
    }

    paths.iter().find_map(|path| {
        roots.iter().find_map(|root| {
            let relative = path.strip_prefix(root).ok()?;
            (!relative.as_os_str().is_empty()).then(|| relative.to_path_buf())
        })
    })
}

/// Shorten a path from the left so the file name remains visible. Path
/// separators are preferred cut points; an over-long file name keeps its tail.
fn shorten_path(path: &str, max_width: usize) -> String {
    if display_width(path) <= max_width {
        return path.to_string();
    }

    let ellipsis = '…';
    for (index, _) in path.match_indices('/') {
        let suffix = &path[index + 1..];
        if suffix.is_empty() {
            continue;
        }

        let candidate = format!("{ellipsis}/{suffix}");
        if display_width(&candidate) <= max_width {
            return candidate;
        }
    }

    let basename = path.rsplit('/').next().unwrap_or(path);
    let content_width = max_width.saturating_sub(1);
    let mut tail: Vec<char> = Vec::new();
    let mut width = 0;
    for character in basename.chars().rev() {
        let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
        if width + character_width > content_width {
            break;
        }
        tail.push(character);
        width += character_width;
    }
    tail.reverse();
    format!("{ellipsis}{}", tail.into_iter().collect::<String>())
}

/// Put the file name first so it stays visible on narrow terminals, followed
/// by its parent path in a dimmer accent color. Paths inside the display root
/// use a distinct color instead of the neutral outside-root styling.
fn style_display_path(display: &str, inside_root: bool) -> String {
    let (parent, name) = match display.rsplit_once('/') {
        Some((parent, name)) if !parent.is_empty() => (Some(parent), name),
        _ => (None, display),
    };

    let (parent_color, name_color) = if inside_root {
        (colors::TEAL, colors::TEAL)
    } else {
        (colors::OVERLAY2, colors::TEXT)
    };

    let name = format_bold(&format_with_color(name, name_color));
    match parent {
        Some(parent) => format!("{name}  {}", format_with_color(parent, parent_color)),
        None => name,
    }
}

fn preview_manual() -> FzfPreview {
    PreviewBuilder::new()
        .header(NerdFont::Edit, "Enter a path")
        .text("Type a path manually in the next prompt.")
        .blank()
        .text("Tips:")
        .bullet("Use ~ for your home directory")
        .bullet("Paste absolute paths")
        .bullet("Trailing / treats input as a folder")
        .build()
}

fn preview_picker() -> FzfPreview {
    PreviewBuilder::new()
        .header(NerdFont::FolderOpen, "Browse with picker")
        .text("Launch the file picker to browse the filesystem.")
        .blank()
        .text("Useful when you want to visually select a path.")
        .build()
}

fn preview_wine_prefix() -> FzfPreview {
    PreviewBuilder::new()
        .header(NerdFont::Wine, "Select Wine prefix")
        .text("Pick a Wine prefix directory for Windows paths.")
        .blank()
        .text("Choose the root of the prefix (usually ends with /drive_c).")
        .build()
}

fn preview_suggestion(_path: &Path) -> FzfPreview {
    FzfPreview::Command(preview_command(PreviewId::FileSuggestion))
}

impl PathInputSelection {
    pub fn to_tilde_path(&self) -> Result<Option<TildePath>> {
        match self {
            PathInputSelection::Manual(input) => {
                if input.is_empty() {
                    return Ok(None);
                }
                Ok(Some(TildePath::from_str(input)))
            }
            PathInputSelection::Picker(path) => Ok(Some(TildePath::new(path.clone()))),
            PathInputSelection::WinePrefix(path) => Ok(Some(TildePath::new(path.clone()))),
            PathInputSelection::Cancelled => Ok(None),
        }
    }

    pub fn to_path_buf(&self) -> Result<Option<PathBuf>> {
        Ok(self.to_tilde_path()?.map(|tilde| tilde.into_path_buf()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_scope_directory_suggestion_opens_picker() {
        let builder = PathInputBuilder::new().scope(FilePickerScope::Files);

        assert!(builder.should_open_picker_for_suggestion(Path::new("/tmp")));
    }

    #[test]
    fn file_scope_file_suggestion_returns_directly() {
        let builder = PathInputBuilder::new().scope(FilePickerScope::Files);

        assert!(!builder.should_open_picker_for_suggestion(Path::new("/tmp/game.exe")));
    }

    #[test]
    fn directory_scope_directory_suggestion_returns_directly() {
        let builder = PathInputBuilder::new().scope(FilePickerScope::Directories);

        assert!(!builder.should_open_picker_for_suggestion(Path::new("/tmp")));
    }

    #[test]
    fn suggestion_options_distinguish_directories_from_files() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("Games");
        std::fs::create_dir_all(&dir).unwrap();
        let file = temp.path().join("Game.exe");
        std::fs::write(&file, b"").unwrap();

        let dir_label =
            crate::ui::text::strip_ansi(&suggestion_option(&dir, None).fzf_display_text());
        let file_label =
            crate::ui::text::strip_ansi(&suggestion_option(&file, None).fzf_display_text());

        assert!(dir_label.contains(char::from(NerdFont::Folder)));
        assert!(file_label.contains(char::from(NerdFont::Windows)));
        assert_ne!(dir_label, file_label);
    }

    #[test]
    fn suggestion_labels_inside_display_root_are_relative() {
        let temp = tempfile::tempdir().unwrap();
        let prefix = temp.path().join("prefix");
        let game = prefix.join("drive_c/Games/MyGame/Game.exe");
        std::fs::create_dir_all(game.parent().unwrap()).unwrap();
        std::fs::write(&game, b"").unwrap();

        let label = crate::ui::text::strip_ansi(
            &suggestion_option(&game, Some(&prefix)).fzf_display_text(),
        );

        assert!(label.contains("Game.exe"));
        assert!(label.contains("drive_c/Games/MyGame"));
        assert!(label.find("Game.exe") < label.find("drive_c/Games/MyGame"));
        assert!(!label.contains(&prefix.display().to_string()));
    }

    #[test]
    fn shortened_suggestion_paths_keep_the_file_name() {
        let path = format!(
            "{}/very/long/directory/tree/that/keeps/going/Game.exe",
            "x".repeat(80)
        );
        let shortened = shorten_path(&path, 40);

        assert!(display_width(&shortened) <= 40);
        assert!(shortened.ends_with("Game.exe"));
    }

    #[test]
    fn suggestion_separators_are_not_selectable() {
        let separator = PathInputOption::separator("Other options");

        assert!(!separator.fzf_is_selectable());
        assert!(
            crate::ui::text::strip_ansi(&separator.fzf_display_text()).contains("Other options")
        );
    }

    #[test]
    fn streaming_suggestions_menu_wires_producer_and_cancels_cleanly() {
        use crate::menu_utils::MockQueue;

        let temp = tempfile::tempdir().unwrap();
        let game_exe = temp.path().join("Game.exe");
        std::fs::write(&game_exe, b"").unwrap();

        let builder = PathInputBuilder::new().streaming_suggestions(Arc::new(move |sink| {
            sink.push(game_exe.clone());
        }));

        let _guard = MockQueue::new().cancel_selection().guard();
        let selection = builder.choose().unwrap();
        assert_eq!(selection, PathInputSelection::Cancelled);
    }
}
