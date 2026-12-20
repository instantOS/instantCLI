//! Ordering of the games listed in the setup picker.

use crate::menu_utils::{MenuSort, compare_names};
use crate::ui::nerd_font::NerdFont;

/// Where a row in the setup picker came from.
///
/// The derived ordering puts local discoveries before repository entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum GameSource {
    Local,
    Repository,
}

/// How the setup picker orders its games.
///
/// The action rows and the Games heading stay fixed; only game rows move.
/// Sorting only reorders the games that have arrived so far, so incremental
/// local discovery and repository results still appear as soon as they are
/// available.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SetupSort {
    /// Games found on this device first, repository entries after.
    LocalFirst,
    /// Repository entries first, games found on this device after.
    RepositoryFirst,
    /// All games together from A to Z.
    Alphabetical,
}

impl Default for SetupSort {
    /// Local discoveries are the fastest and most actionable entries, so they
    /// start at the top while the rest of the list is still loading.
    fn default() -> Self {
        Self::LocalFirst
    }
}

impl MenuSort for SetupSort {
    const ALL: &'static [Self] = &[Self::LocalFirst, Self::RepositoryFirst, Self::Alphabetical];

    const GAMEPAD_NAVIGATION: bool = true;

    const CHOOSER_TITLE: &'static str = "Sort Setup Games";

    const CHOOSER_SUBTITLE: &'static str = "Choose the order of the setup list.";

    fn label(self) -> &'static str {
        match self {
            Self::LocalFirst => "Local first",
            Self::RepositoryFirst => "Repository first",
            Self::Alphabetical => "Alphabetical",
        }
    }

    fn icon(self) -> NerdFont {
        match self {
            Self::LocalFirst => NerdFont::Desktop,
            Self::RepositoryFirst => NerdFont::BackupRestore,
            Self::Alphabetical => NerdFont::List,
        }
    }

    fn detail(self) -> &'static str {
        match self {
            Self::LocalFirst => {
                "Games found on this device are listed before games from repositories."
            }
            Self::RepositoryFirst => {
                "Games from repositories are listed before games found on this device."
            }
            Self::Alphabetical => "Local and repository games are listed together from A to Z.",
        }
    }

    fn note(self) -> &'static str {
        match self {
            Self::LocalFirst | Self::RepositoryFirst => "Each group is alphabetical.",
            Self::Alphabetical => "Where each game was found is ignored.",
        }
    }
}

/// Put game rows in the chosen order without waiting for discovery to finish.
pub(super) fn sort_by_source(games: &mut [super::model::GameRow], sort: SetupSort) {
    games.sort_by(|left, right| {
        let by_name = || compare_names(&left.name, &right.name);
        match sort {
            SetupSort::LocalFirst => left.source.cmp(&right.source).then_with(by_name),
            SetupSort::RepositoryFirst => right.source.cmp(&left.source).then_with(by_name),
            SetupSort::Alphabetical => by_name(),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_first_is_the_default_order() {
        assert_eq!(SetupSort::default(), SetupSort::LocalFirst);
        assert_eq!(SetupSort::ALL[0], SetupSort::LocalFirst);
    }

    #[test]
    fn local_rows_sort_before_repository_rows() {
        assert!(GameSource::Local < GameSource::Repository);
    }
}
