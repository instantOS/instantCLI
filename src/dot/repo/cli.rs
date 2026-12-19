use clap::{Args, Subcommand};
use clap_complete::engine::ArgValueCompleter;

#[derive(Subcommand, Debug)]
pub enum RepoCommands {
    /// List all configured repositories
    List,
    /// Clone a new repository (and immediately apply)
    Clone(CloneArgs),
    /// Remove a repository
    Remove {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        #[arg(long)]
        keep_files: bool,
    },
    /// Show detailed repository information
    Info {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
    },
    /// Enable a disabled repository
    Enable {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
    },
    /// Disable a repository temporarily
    Disable {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
    },
    /// Subdirectory management
    Subdirs {
        #[command(subcommand)]
        command: SubdirCommands,
    },
    /// Set read-only status for a repository
    SetReadOnly {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        #[arg(action = clap::ArgAction::Set, value_parser = clap::builder::BoolishValueParser::new())]
        read_only: bool,
    },
    /// Show git repository status (working directory and branch state)
    Status {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: Option<String>,
    },
    /// Open repository in lazygit
    Lazygit {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: Option<String>,
    },
    /// Open repository in a new shell
    Shell {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: Option<String>,
    },
}

#[derive(Subcommand, Debug)]
pub enum SubdirCommands {
    /// List available subdirectories
    List {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        #[arg(long)]
        active: bool,
    },
    /// Set active subdirectories
    Set {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        subdirs: Vec<String>,
    },
    /// Enable a subdirectory
    Enable {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        subdir: String,
    },
    /// Disable a subdirectory
    Disable {
        #[arg(add = ArgValueCompleter::new(crate::completions::repo_name_completion))]
        name: String,
        subdir: String,
    },
}
#[derive(Args, Debug, Clone)]
pub struct CloneArgs {
    pub url: String,
    #[arg(long)]
    pub name: Option<String>,
    #[arg(long, short = 'b')]
    pub branch: Option<String>,
    /// Record this URL as the repository origin instead of the clone source
    /// (clone from a local snapshot while later updates pull from the network).
    #[arg(long)]
    pub origin: Option<String>,
    #[arg(long, conflicts_with = "force_write")]
    pub read_only: bool,
    #[arg(long)]
    pub force_write: bool,
    #[command(flatten)]
    pub root_flags: crate::dot::commands::RootFlags,
}
