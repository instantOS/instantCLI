//! Compact rows shared by static, channel-fed, live, and checklist menus.
//!
//! Fields are display, base64 selection key, optional validated live ID,
//! preview kind, base64 preview content, and base64 preview argument.

use std::process::Command;

use anyhow::{Context, Result};
use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::preview;
use super::types::FzfSelectable;

pub(super) const DELIMITER: char = '\x1f';
pub(super) const ID_FIELD: usize = 3;
pub(super) const SHADOW_PADDING: usize = 100;
pub(super) const SELECTABLE_MARKER: &str = "\u{2060}";

#[derive(Default)]
pub(super) struct Input {
    pub text: String,
    pub has_preview: bool,
    pub has_keywords: bool,
}

pub(super) fn clean_display(text: &str) -> String {
    text.replace(['\r', '\n', DELIMITER, '\0'], " ")
}

pub(super) fn append_shadow_keywords(
    display: &mut String,
    keywords: &str,
    padding: usize,
    separator: Option<char>,
) {
    if !keywords.is_empty() {
        display.extend(std::iter::repeat_n(' ', padding));
        display.extend(separator);
        display.push_str(keywords);
    }
}

pub(super) fn configure(cmd: &mut Command, has_preview: bool, hide_keywords: bool) {
    cmd.arg(format!("--delimiter={DELIMITER}"))
        .arg("--with-nth=1");
    if hide_keywords {
        cmd.arg("--no-hscroll");
    }
    if has_preview {
        // The sentinel preserves trailing newlines in the decoded argument.
        cmd.arg("--preview").arg(
            "case {4} in
             T) printf '%s' {5} | base64 -d ;;
             C) key=$(printf '%s' {6} | base64 -d; printf .)
                printf '%s' {5} | base64 -d | bash -s -- \"${key%.}\" ;;
             esac",
        );
    }
}

pub(super) fn encode(
    item: &impl FzfSelectable,
    selection: &str,
    live_id: Option<&str>,
    separator_mode: bool,
) -> String {
    let mut input = Input::default();
    input.push(item, selection, live_id, separator_mode);
    input.text
}

impl Input {
    fn push(
        &mut self,
        item: &impl FzfSelectable,
        selection: &str,
        live_id: Option<&str>,
        separator_mode: bool,
    ) {
        let keywords = clean_display(&item.fzf_search_keywords().join(" "));
        let preview_key = live_id.unwrap_or(selection);
        let (kind, content) = preview::encode(item.fzf_preview(), preview_key);
        self.has_preview |= kind != "N";
        self.has_keywords |= !keywords.is_empty();

        if !self.text.is_empty() {
            self.text.push('\n');
        }
        if separator_mode && item.fzf_is_selectable() {
            self.text.push_str(SELECTABLE_MARKER);
        }
        self.text.push_str(&clean_display(&item.fzf_display_text()));
        append_shadow_keywords(&mut self.text, &keywords, SHADOW_PADDING, None);
        self.text.push(DELIMITER);
        STANDARD.encode_string(selection, &mut self.text);
        for field in [live_id.unwrap_or_default(), kind, &content] {
            self.text.push(DELIMITER);
            self.text.push_str(field);
        }
        self.text.push(DELIMITER);
        STANDARD.encode_string(preview_key, &mut self.text);
    }
}

pub(super) fn selection_key(row: &str) -> Result<String> {
    let (_, metadata) = row
        .split_once(DELIMITER)
        .context("fzf returned a selection without an item key")?;
    let (selection, _) = metadata
        .split_once(DELIMITER)
        .context("fzf returned a selection without an item key")?;
    let key = STANDARD.decode(selection).context("Invalid fzf item key")?;
    String::from_utf8(key).context("Invalid UTF-8 in fzf item key")
}

pub(super) fn input(items: &[impl FzfSelectable], separator_mode: bool) -> Input {
    let mut input = Input::default();
    for item in items {
        input.push(item, &item.fzf_key(), None, separator_mode);
    }
    input
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::common::shell::shell_quote;
    use crate::menu_utils::FzfPreview;

    #[derive(Default)]
    struct PreviewItem {
        preview_calls: Cell<usize>,
    }

    impl FzfSelectable for PreviewItem {
        fn fzf_display_text(&self) -> String {
            "\x1b[31mLabel\x1b[0m".into()
        }

        fn fzf_search_keywords(&self) -> &[&str] {
            &["alias\x1fother\nline\0end"]
        }

        fn fzf_preview(&self) -> FzfPreview {
            self.preview_calls.set(self.preview_calls.get() + 1);
            FzfPreview::Command("printf '%s' \"$1\"".into())
        }
    }

    #[test]
    fn input_reports_previews_and_keywords_from_the_encoded_rows() {
        let items = [PreviewItem::default(), PreviewItem::default()];
        let rendered = input(&items, false);
        assert!(rendered.has_preview);
        assert!(rendered.has_keywords);
        assert_eq!(rendered.text.lines().count(), 2);
        assert!(items.iter().all(|item| item.preview_calls.get() == 1));

        let plain = input(&["plain"], false);
        assert!(!plain.has_preview);
        assert!(!plain.has_keywords);
    }

    #[test]
    fn shadow_keywords_keep_the_fields_aligned_and_preview_receives_the_original_id() -> Result<()>
    {
        let id = "  option'\x1fnext\n";
        let encoded = encode(&PreviewItem::default(), id, None, true);
        let fields = encoded.split(DELIMITER).collect::<Vec<_>>();
        assert_eq!(fields.len(), 6);
        assert!(fields[0].starts_with("\u{2060}\x1b[31mLabel\x1b[0m"));
        assert!(fields[0].ends_with("alias other line end"));
        assert_eq!(selection_key(&encoded)?, id);

        let mut fzf = Command::new("fzf");
        configure(&mut fzf, true, true);
        let preview = fzf.get_args().last().unwrap().to_str().unwrap();
        let command = preview
            .replace("{4}", &shell_quote(fields[3]))
            .replace("{5}", &shell_quote(fields[4]))
            .replace("{6}", &shell_quote(fields[5]));
        let output = Command::new("sh").arg("-c").arg(command).output()?;
        assert!(output.status.success());
        assert_eq!(output.stdout, id.as_bytes());
        Ok(())
    }
}
