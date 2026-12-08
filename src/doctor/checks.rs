//! Health checks for `ins doctor`.

use std::path::Path;

use crate::doctor::{CheckStatus, DoctorCheck, PrivilegeLevel};

pub mod audio;
pub mod completions;
pub mod display;
mod kernel;
pub mod locale;
pub mod nerdfont;
pub mod network;
pub mod security;
pub mod session;
pub mod storage;
pub mod system;
pub mod tools;

pub use audio::PipewireSessionManagerCheck;
pub use completions::{ShellCompletionCheck, ZshHealthCheck};
pub use display::{SwayDisplayCheck, SwaySetupCheck};
pub use kernel::KernelRebootCheck;
pub use locale::LocaleCheck;
pub use nerdfont::NerdFontCheck;
pub use network::{InstantKeyringCheck, InstantRepoCheck, InternetCheck, PacmanMirrorCheck};
pub use security::{FaillockCheck, PolkitAgentCheck, SshAuthSockCheck};
pub use session::SessionEnvironmentCheck;
pub use storage::{
    PacmanCacheCheck, PacmanDbSyncCheck, PacmanStaleDownloadsCheck, SmartHealthCheck,
    SteamCompatdataOrphansCheck, TrashBinSizeCheck, YayCacheCheck,
};
pub use system::{ClockSynchronizationCheck, PendingUpdatesCheck, SwapCheck};
pub use tools::{BatCheck, FzfVersionCheck, GitConfigCheck};

fn is_container() -> bool {
    Path::new("/.dockerenv").exists() || Path::new("/run/.containerenv").exists()
}
