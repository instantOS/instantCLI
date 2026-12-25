use anyhow::Result;

use crate::menu::protocol::FzfPreview;
use crate::menu_utils::{DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::ui::catppuccin::{format_back_icon, format_icon_colored};
use crate::ui::nerd_font::NerdFont;
use crate::ui::preview::PreviewBuilder;

#[derive(Clone)]
pub(super) struct Choice<T> {
    pub icon: NerdFont,
    pub color: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub tip: &'static str,
    pub value: T,
}

impl<T: Clone> FzfSelectable for Choice<T> {
    fn fzf_display_text(&self) -> String {
        let icon = if self.icon == NerdFont::ArrowLeft {
            format_back_icon()
        } else {
            format_icon_colored(self.icon, self.color)
        };
        format!("{icon} {}", self.label)
    }

    fn fzf_key(&self) -> String {
        self.label.to_string()
    }

    fn fzf_preview(&self) -> FzfPreview {
        PreviewBuilder::new()
            .header(self.icon, self.label)
            .text(self.description)
            .blank()
            .subtext(self.tip)
            .build()
    }
}

pub(super) fn select<T: FzfSelectable + Clone>(
    header: HeaderBuilder,
    choices: Vec<T>,
) -> Result<Option<T>> {
    match FzfWrapper::builder()
        .gamepad_navigation(true)
        .header(header)
        .prompt("Select")
        .responsive_layout()
        .items(choices)
        .padded()
        .select_one()?
    {
        DialogOutcome::Submitted(choice) => Ok(Some(choice)),
        DialogOutcome::Cancelled => Ok(None),
    }
}
