use anyhow::{Context, Result, ensure};

use crate::common::package::{PackageManager, pacman_installed_sizes};
use crate::common::shell::shell_quote;
use crate::menu_utils::{
    ChoiceFrame, DialogOutcome, FzfPreview, FzfSelectable, FzfWrapper, MenuSort, SelectionHandoff,
    choose_sort, sort_keybind,
};
use crate::preview::{PreviewId, preview_command};
use crate::ui::nerd_font::NerdFont;

use super::{installed_package_picker, select_streaming_packages};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum PackageSort {
    #[default]
    Default,
    InstalledSize,
}

impl MenuSort for PackageSort {
    const ALL: &'static [Self] = &[Self::Default, Self::InstalledSize];
    const CHOOSER_TITLE: &'static str = "Sort Installed Packages";
    const CHOOSER_SUBTITLE: &'static str = "Choose how to order the installed package list.";

    fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::InstalledSize => "Installed size",
        }
    }

    fn icon(self) -> NerdFont {
        match self {
            Self::Default => NerdFont::List,
            Self::InstalledSize => NerdFont::HardDrive,
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Default => {
                "List packages in Pacman's order and rank search results by relevance."
            }
            Self::InstalledSize => {
                "List the largest installed packages first, even while filtering."
            }
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Default => "Browse packages as Pacman lists them.",
            Self::InstalledSize => "Packages with equal sizes are ordered by name.",
        }
    }
}

#[derive(Clone)]
struct PacmanPackage(String);

impl FzfSelectable for PacmanPackage {
    fn fzf_display_text(&self) -> String {
        self.0.clone()
    }

    fn fzf_key(&self) -> String {
        self.0.clone()
    }

    fn fzf_preview(&self) -> FzfPreview {
        let command = preview_command(PreviewId::InstalledPackage);
        let key = shell_quote(&format!("pacman\t{}", self.0));
        FzfPreview::Command(command.replace("\"$1\"", &key))
    }
}

pub(super) fn select_pacman_packages(sort: &mut PackageSort) -> Result<Vec<String>> {
    let handoff = SelectionHandoff::new()?;
    let binds = [sort_keybind()?];
    let key = binds[0].keyboard_key().context("Missing sort key")?;
    let mut previous = None;
    let mut by_size = None;

    loop {
        if *sort == PackageSort::InstalledSize && by_size.is_none() {
            match size_frame() {
                Ok(frame) => by_size = Some(frame),
                Err(error) => {
                    FzfWrapper::message(&format!(
                        "Could not sort by installed size.\n\n{error:#}"
                    ))?;
                    *sort = PackageSort::Default;
                }
            }
        }

        let builder = handoff.configure(
            installed_package_picker(PackageManager::Pacman, Some(sort.label())),
            key,
            previous.as_ref(),
        )?;
        let packages = match (*sort, &by_size) {
            (PackageSort::InstalledSize, Some(frame)) => match builder
                .args(["--no-sort"])
                .live_items(frame.clone())?
                .0
                .keybinds(&binds)
                .select_many()?
            {
                DialogOutcome::Submitted(selection) => selection
                    .items
                    .into_iter()
                    .map(|package| package.0)
                    .collect(),
                DialogOutcome::Cancelled => Vec::new(),
            },
            _ => select_streaming_packages(builder, PackageManager::Pacman, &binds)?,
        };

        let Some(state) = handoff.saved_state()? else {
            return Ok(packages);
        };
        previous = Some(state);
        if let Some(chosen) = choose_sort(*sort)? {
            *sort = chosen;
        }
    }
}

fn size_frame() -> Result<ChoiceFrame<PacmanPackage>> {
    let mut packages = pacman_installed_sizes()?;
    ensure!(
        !packages.is_empty(),
        "No installed packages found in the pacman database"
    );
    packages.sort_unstable_by(|(left_name, left_size), (right_name, right_size)| {
        right_size
            .cmp(left_size)
            .then_with(|| left_name.cmp(right_name))
    });
    Ok(ChoiceFrame::from_items(
        packages.into_iter().map(|(name, _)| PacmanPackage(name)),
    ))
}
