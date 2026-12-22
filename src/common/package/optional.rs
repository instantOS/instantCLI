//! Optional dependency prompts.
//!
//! Optional dependencies are still ordinary [`Dependency`] declarations; the
//! question owns the prompt context and preference identity. A user choosing
//! "never ask again" suppresses that question + dependency pair only.
//!
//! Suppressed prompts are stored in
//! `$XDG_DATA_HOME/instant/optional_dependencies.toml`. Delete the file to
//! reset all suppressed prompts.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::batch::{Confirmation, InstallBatch};
use super::{Dependency, PackageDefinition, PackageManager};
use crate::menu_utils::{DialogOutcome, FzfSelectable, FzfWrapper, HeaderBuilder};
use crate::ui::catppuccin::{colors, format_icon_colored};
use crate::ui::nerd_font::NerdFont;

const OPTIONAL_DEPENDENCIES_FILE: &str = "optional_dependencies.toml";

/// A question that can offer to install an optional dependency.
#[derive(Debug, Clone, Copy)]
pub struct OptionalDependencyQuestion {
    /// Stable question identity. Change this when the meaning of the question
    /// changes so prior "never ask" answers do not carry over.
    pub id: &'static str,
    /// The dependency to install if the user accepts.
    pub dependency: &'static Dependency,
    /// Short title shown in the prompt header.
    pub title: &'static str,
    /// Why the dependency is useful, shown in the prompt header.
    pub reason: &'static str,
}

impl OptionalDependencyQuestion {
    /// Preference key scoped to this question and dependency.
    pub fn preference_key(&self) -> String {
        format!("{}.{}", self.id, self.dependency.name)
    }
}

/// Result of offering an optional dependency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OptionalDependencyOutcome {
    Installed,
    AlreadyInstalled,
    SkippedNotNow,
    SkippedByPreference,
    NotAvailable { hint: String },
    Failed { reason: String },
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct OptionalDependencyData {
    #[serde(default)]
    never_ask: BTreeSet<String>,
}

fn storage_path() -> Result<PathBuf> {
    Ok(crate::common::paths::instant_data_dir()?.join(OPTIONAL_DEPENDENCIES_FILE))
}

fn load_data() -> Result<OptionalDependencyData> {
    let path = storage_path()?;
    if !path.exists() {
        return Ok(OptionalDependencyData::default());
    }
    let contents = fs::read_to_string(&path).with_context(|| {
        format!(
            "reading optional dependency preferences from {}",
            path.display()
        )
    })?;
    toml::from_str(&contents).with_context(|| {
        format!(
            "parsing optional dependency preferences at {}",
            path.display()
        )
    })
}

fn save_data(data: &OptionalDependencyData) -> Result<()> {
    let path = storage_path()?;
    let contents =
        toml::to_string_pretty(data).context("serializing optional dependency preferences")?;
    fs::write(&path, contents).with_context(|| {
        format!(
            "writing optional dependency preferences to {}",
            path.display()
        )
    })
}

fn is_suppressed(question: &OptionalDependencyQuestion) -> Result<bool> {
    Ok(load_data()?.never_ask.contains(&question.preference_key()))
}

fn record_never_ask(question: &OptionalDependencyQuestion) -> Result<()> {
    let mut data = load_data()?;
    if data.never_ask.insert(question.preference_key()) {
        save_data(&data)?;
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptChoice {
    Install,
    NotNow,
    NeverAsk,
}

impl FzfSelectable for PromptChoice {
    fn fzf_display_text(&self) -> String {
        match self {
            Self::Install => format!(
                "{} Install now",
                format_icon_colored(NerdFont::Download, colors::GREEN)
            ),
            Self::NotNow => format!(
                "{} Not now",
                format_icon_colored(NerdFont::Clock, colors::YELLOW)
            ),
            Self::NeverAsk => format!(
                "{} Never ask again",
                format_icon_colored(NerdFont::BellSlash, colors::RED)
            ),
        }
    }

    fn fzf_key(&self) -> String {
        match self {
            Self::Install => "install".to_string(),
            Self::NotNow => "not-now".to_string(),
            Self::NeverAsk => "never".to_string(),
        }
    }
}

fn prompt_choice(
    question: &OptionalDependencyQuestion,
    package: &PackageDefinition,
) -> Result<PromptChoice> {
    let manager = package.manager();
    let mut header = HeaderBuilder::new(NerdFont::Package, format!("Optional: {}", question.title))
        .subtitle(question.reason)
        .field(
            "Package",
            format!("{} ({})", package.package_name(), manager.display_name()),
        );

    if manager == PackageManager::Mise {
        header = header.line("Mise will update the global mise configuration.");
    }

    let choices = vec![
        PromptChoice::Install,
        PromptChoice::NotNow,
        PromptChoice::NeverAsk,
    ];
    match FzfWrapper::builder()
        .gamepad_navigation(true)
        .responsive_layout()
        .prompt("Select")
        .header(header.build())
        .initial_index(1)
        .items(choices)
        .select_one()?
    {
        DialogOutcome::Submitted(choice) => Ok(choice),
        DialogOutcome::Cancelled => Ok(PromptChoice::NotNow),
    }
}

/// Offer to install an optional dependency using the standard package
/// selection rules. A "never ask again" choice is persisted per question and
/// dependency and does not affect other questions asking for the same tool.
pub fn ensure_optional(question: &OptionalDependencyQuestion) -> Result<OptionalDependencyOutcome> {
    let dependency = question.dependency;
    if dependency.is_installed() {
        super::expose_dependency_commands(&[dependency])?;
        return Ok(OptionalDependencyOutcome::AlreadyInstalled);
    }

    if is_suppressed(question)? {
        return Ok(OptionalDependencyOutcome::SkippedByPreference);
    }

    let Some(package) = dependency.get_best_package() else {
        return Ok(OptionalDependencyOutcome::NotAvailable {
            hint: dependency.install_hint(),
        });
    };

    match prompt_choice(question, package)? {
        PromptChoice::NotNow => Ok(OptionalDependencyOutcome::SkippedNotNow),
        PromptChoice::NeverAsk => {
            record_never_ask(question)?;
            Ok(OptionalDependencyOutcome::SkippedByPreference)
        }
        PromptChoice::Install => {
            let mut batch = InstallBatch::new();
            batch.add_resolved(dependency, package);
            match batch.execute(Confirmation::Prompt) {
                Ok(true) => {
                    let state = dependency.probe();
                    if state.installed {
                        super::expose_dependency_commands(&[dependency])?;
                        Ok(OptionalDependencyOutcome::Installed)
                    } else {
                        Ok(OptionalDependencyOutcome::Failed {
                            reason: format!("{} was not found after installation", dependency.name),
                        })
                    }
                }
                Ok(false) => Ok(OptionalDependencyOutcome::Failed {
                    reason: "installation was cancelled after an error".to_string(),
                }),
                Err(error) => Ok(OptionalDependencyOutcome::Failed {
                    reason: format!("{error:#}"),
                }),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::package::{MiseBackend, MiseTool};
    use crate::common::requirements::DependencyProbe;
    use crate::dot::test_util::EnvGuard;
    use crate::menu_utils::{MockQueue, scripted_responses_remaining};
    use std::os::unix::fs::PermissionsExt;

    static TEST_DEP: Dependency = Dependency {
        name: "dummy",
        packages: &[PackageDefinition::mise(MiseTool::new(
            "dummy",
            MiseBackend::Aqua {
                package: "owner/dummy",
            },
            "1.0.0",
        ))],
        probes: &[DependencyProbe::WhichSucceeds("dummy")],
    };

    static TEST_QUESTION: OptionalDependencyQuestion = OptionalDependencyQuestion {
        id: "test_question",
        dependency: &TEST_DEP,
        title: "Dummy tool",
        reason: "Used for testing optional prompts.",
    };

    static OTHER_QUESTION: OptionalDependencyQuestion = OptionalDependencyQuestion {
        id: "other_question",
        dependency: &TEST_DEP,
        title: "Another dummy question",
        reason: "Used for testing scoped preferences.",
    };

    static OTHER_DEP: Dependency = Dependency {
        name: "other",
        packages: &[PackageDefinition::pacman("other")],
        probes: &[DependencyProbe::WhichSucceeds("other")],
    };

    static SAME_QUESTION_OTHER_DEP: OptionalDependencyQuestion = OptionalDependencyQuestion {
        id: "test_question",
        dependency: &OTHER_DEP,
        title: "Other tool",
        reason: "Used for testing scoped preferences.",
    };

    static MISSING_DEP: Dependency = Dependency {
        name: "missing-dummy",
        packages: &[],
        probes: &[DependencyProbe::WhichSucceeds(
            "definitely-not-installed-dummy",
        )],
    };

    static MISSING_QUESTION: OptionalDependencyQuestion = OptionalDependencyQuestion {
        id: "missing_question",
        dependency: &MISSING_DEP,
        title: "Missing tool",
        reason: "Used for testing unavailable optional prompts.",
    };

    fn setup_fake_mise(
        temp: &tempfile::TempDir,
    ) -> Result<(EnvGuard, EnvGuard, EnvGuard, std::path::PathBuf)> {
        let bin = temp.path().join("bin");
        fs::create_dir_all(&bin)?;
        let log = temp.path().join("mise.log");
        let log_str = log.to_string_lossy().to_string();
        let bin_str = bin.to_string_lossy().to_string();
        let mise = bin.join("mise");
        fs::write(
            &mise,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" >> {log_str:?}\nif [ \"$1\" = \"use\" ]; then\n  printf '#!/bin/sh\\nexit 0\\n' > {bin_str:?}/dummy\n  chmod +x {bin_str:?}/dummy\nfi\nexit 0\n"
            ),
        )?;
        fs::set_permissions(&mise, fs::Permissions::from_mode(0o755))?;

        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        let path_guard = EnvGuard::set("PATH", std::env::join_paths(paths)?);
        let home_guard = EnvGuard::set("HOME", temp.path());
        let data_guard = EnvGuard::set("XDG_DATA_HOME", temp.path().join("data"));
        Ok((path_guard, home_guard, data_guard, log))
    }

    #[test]
    #[serial_test::serial]
    fn never_ask_is_scoped_to_question_and_dependency() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let _home = EnvGuard::set("HOME", temp.path());
        let _data = EnvGuard::set("XDG_DATA_HOME", temp.path().join("data"));

        assert!(!is_suppressed(&TEST_QUESTION)?);
        record_never_ask(&TEST_QUESTION)?;
        assert!(is_suppressed(&TEST_QUESTION)?);
        assert!(!is_suppressed(&OTHER_QUESTION)?);
        assert!(!is_suppressed(&SAME_QUESTION_OTHER_DEP)?);

        let path = storage_path()?;
        assert!(path.ends_with("instant/optional_dependencies.toml"));
        fs::remove_file(path)?;
        assert!(!is_suppressed(&TEST_QUESTION)?);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn prompt_choices_map_to_expected_actions() -> Result<()> {
        let package = PackageDefinition::pacman("dummy");

        {
            let _mock = MockQueue::new().select_index(0).guard();
            assert_eq!(
                prompt_choice(&TEST_QUESTION, &package)?,
                PromptChoice::Install
            );
            assert_eq!(scripted_responses_remaining(), 0);
        }
        {
            let _mock = MockQueue::new().select_index(1).guard();
            assert_eq!(
                prompt_choice(&TEST_QUESTION, &package)?,
                PromptChoice::NotNow
            );
            assert_eq!(scripted_responses_remaining(), 0);
        }
        {
            let _mock = MockQueue::new().select_index(2).guard();
            assert_eq!(
                prompt_choice(&TEST_QUESTION, &package)?,
                PromptChoice::NeverAsk
            );
            assert_eq!(scripted_responses_remaining(), 0);
        }
        {
            let _mock = MockQueue::new().cancel_selection().guard();
            assert_eq!(
                prompt_choice(&TEST_QUESTION, &package)?,
                PromptChoice::NotNow
            );
            assert_eq!(scripted_responses_remaining(), 0);
        }
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn install_path_runs_batch_once_and_reports_installed() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (_path, _home, _data, log) = setup_fake_mise(&temp)?;
        let _mock = MockQueue::new().select_index(0).message_ack().guard();

        let outcome = ensure_optional(&TEST_QUESTION)?;
        assert_eq!(outcome, OptionalDependencyOutcome::Installed);
        assert_eq!(scripted_responses_remaining(), 0);
        let logged = fs::read_to_string(log)?;
        assert!(logged.contains("use"));
        assert!(logged.contains("-g"));
        assert!(logged.contains("aqua:owner/dummy@1.0.0"));
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn not_now_does_not_persist_a_never_preference() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (_path, _home, _data, _log) = setup_fake_mise(&temp)?;
        let _mock = MockQueue::new().select_index(1).guard();

        let outcome = ensure_optional(&TEST_QUESTION)?;
        assert_eq!(outcome, OptionalDependencyOutcome::SkippedNotNow);
        assert!(!is_suppressed(&TEST_QUESTION)?);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn never_ask_skips_future_prompts_without_prompting() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let (_path, _home, _data, _log) = setup_fake_mise(&temp)?;
        {
            let _mock = MockQueue::new().select_index(2).guard();
            assert_eq!(
                ensure_optional(&TEST_QUESTION)?,
                OptionalDependencyOutcome::SkippedByPreference
            );
        }

        assert!(is_suppressed(&TEST_QUESTION)?);
        assert_eq!(
            ensure_optional(&TEST_QUESTION)?,
            OptionalDependencyOutcome::SkippedByPreference
        );
        assert_eq!(scripted_responses_remaining(), 0);
        Ok(())
    }

    #[test]
    #[serial_test::serial]
    fn already_installed_skips_prompt_and_unavailable_reports_hint() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let bin = temp.path().join("bin");
        fs::create_dir_all(&bin)?;
        let dummy = bin.join("dummy");
        fs::write(&dummy, "#!/bin/sh\nexit 0\n")?;
        fs::set_permissions(&dummy, fs::Permissions::from_mode(0o755))?;
        let old_path = std::env::var_os("PATH").unwrap_or_default();
        let mut paths = vec![bin];
        paths.extend(std::env::split_paths(&old_path));
        let _path = EnvGuard::set("PATH", std::env::join_paths(paths)?);
        let _home = EnvGuard::set("HOME", temp.path());
        let _data = EnvGuard::set("XDG_DATA_HOME", temp.path().join("data"));

        assert_eq!(
            ensure_optional(&TEST_QUESTION)?,
            OptionalDependencyOutcome::AlreadyInstalled
        );
        assert!(matches!(
            ensure_optional(&MISSING_QUESTION)?,
            OptionalDependencyOutcome::NotAvailable { .. }
        ));
        Ok(())
    }
}
