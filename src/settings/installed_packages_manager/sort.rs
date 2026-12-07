use anyhow::{Context, Result, ensure};

use crate::common::package::{PackageManager, PacmanInstalledPackage, pacman_installed_packages};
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
    Name,
    InstalledSize,
    RecentlyInstalled,
}

impl PackageSort {
    fn metadata_key(self) -> Option<fn(&PacmanInstalledPackage) -> Option<u64>> {
        match self {
            Self::Default | Self::Name => None,
            Self::InstalledSize => Some(|package| Some(package.size_bytes)),
            Self::RecentlyInstalled => Some(|package| package.installed_at),
        }
    }
}

impl MenuSort for PackageSort {
    const ALL: &'static [Self] = &[
        Self::Default,
        Self::Name,
        Self::InstalledSize,
        Self::RecentlyInstalled,
    ];
    const CHOOSER_TITLE: &'static str = "Sort Installed Packages";
    const CHOOSER_SUBTITLE: &'static str = "Choose how to order the installed package list.";

    fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Name => "Name (A–Z)",
            Self::InstalledSize => "Installed size",
            Self::RecentlyInstalled => "Recently installed or upgraded",
        }
    }

    fn icon(self) -> NerdFont {
        match self {
            Self::Default => NerdFont::Search,
            Self::Name => NerdFont::List,
            Self::InstalledSize => NerdFont::HardDrive,
            Self::RecentlyInstalled => NerdFont::Clock,
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::Default => {
                "List packages in Pacman's order and rank search results by relevance."
            }
            Self::Name => "Keep alphabetical order while filtering.",
            Self::InstalledSize => {
                "List the largest installed packages first, even while filtering."
            }
            Self::RecentlyInstalled => {
                "List packages by when their current version was installed, newest first."
            }
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::Default => "Browse packages as Pacman lists them.",
            Self::Name => "Uses Pacman's package name order.",
            Self::InstalledSize => "Packages with equal sizes are ordered by name.",
            Self::RecentlyInstalled => {
                "Dates that match are ordered by name. Packages without a date come last."
            }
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
    let mut metadata = None;
    let mut sorted = None;

    loop {
        if let Some(metadata_key) = sort.metadata_key()
            && !sorted.as_ref().is_some_and(|(order, _)| order == sort)
        {
            match metadata_frame(&mut metadata, metadata_key) {
                Ok(frame) => sorted = Some((*sort, frame)),
                Err(error) => {
                    FzfWrapper::message(&format!(
                        "Could not load package metadata for {}.\n\n{error:#}",
                        sort.label()
                    ))?;
                    *sort = PackageSort::Default;
                }
            }
        }

        let mut builder = handoff.configure(
            installed_package_picker(PackageManager::Pacman, Some(sort.label())),
            key,
            previous.as_ref(),
        )?;
        // Pacman already streams names in order. Disabling fuzzy ranking is
        // sufficient to keep alphabetical order when a query is entered.
        if *sort != PackageSort::Default {
            builder = builder.args(["--no-sort"]);
        }
        let packages = match &sorted {
            Some((order, frame)) if order == sort => match builder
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

fn metadata_frame(
    metadata: &mut Option<Vec<PacmanInstalledPackage>>,
    key: fn(&PacmanInstalledPackage) -> Option<u64>,
) -> Result<ChoiceFrame<PacmanPackage>> {
    let packages = match metadata {
        Some(packages) => packages,
        None => {
            let packages = pacman_installed_packages()?;
            ensure!(
                !packages.is_empty(),
                "No installed packages found in the pacman database"
            );
            metadata.insert(packages)
        }
    };
    packages.sort_unstable_by(|left, right| {
        key(right)
            .cmp(&key(left))
            .then_with(|| left.name.cmp(&right.name))
    });
    Ok(ChoiceFrame::from_items(
        packages
            .iter()
            .map(|package| PacmanPackage(package.name.clone())),
    ))
}
