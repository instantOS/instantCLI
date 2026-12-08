use super::{DoctorCheck, checks::*};
use std::collections::HashMap;

pub type CheckFactory = fn() -> Box<dyn DoctorCheck + Send + Sync>;

pub struct CheckRegistry {
    checks: HashMap<&'static str, CheckFactory>,
}

impl CheckRegistry {
    pub fn new() -> Self {
        let mut registry = CheckRegistry {
            checks: HashMap::new(),
        };

        // Register all checks
        registry.register::<InternetCheck>("internet");
        registry.register::<PacmanMirrorCheck>("pacman-mirror");
        registry.register::<InstantRepoCheck>("instant-repo");
        registry.register::<InstantKeyringCheck>("instant-keyring");
        registry.register::<LocaleCheck>("locale");
        registry.register::<NerdFontCheck>("nerd-font");
        registry.register::<PacmanCacheCheck>("pacman-cache");
        registry.register::<YayCacheCheck>("yay-cache");
        registry.register::<TrashBinSizeCheck>("trash-size");
        registry.register::<SteamCompatdataOrphansCheck>("steam-compatdata-orphans");
        registry.register::<PacmanStaleDownloadsCheck>("pacman-stale-downloads");
        registry.register::<SwapCheck>("swap");
        registry.register::<ClockSynchronizationCheck>("clock-sync");
        registry.register::<PendingUpdatesCheck>("pending-updates");
        registry.register::<KernelRebootCheck>("kernel-reboot");
        registry.register::<SmartHealthCheck>("smart-health");
        registry.register::<PacmanDbSyncCheck>("pacman-db-sync");
        registry.register::<SwayDisplayCheck>("sway-display");
        registry.register::<SwaySetupCheck>("sway-setup");
        registry.register::<PolkitAgentCheck>("polkit-agent");
        registry.register::<FaillockCheck>("faillock-status");
        registry.register::<BatCheck>("bat-cache");
        registry.register::<FzfVersionCheck>("fzf-version");
        registry.register::<GitConfigCheck>("git-config");
        registry.register::<ShellCompletionCheck>("shell-completions");
        registry.register::<ZshHealthCheck>("zsh-health");
        registry.register::<PipewireSessionManagerCheck>("pipewire-session-manager");
        registry.register::<SshAuthSockCheck>("ssh-auth-sock");
        registry.register::<SessionEnvironmentCheck>("session-environment");

        registry
    }

    fn register<T: DoctorCheck + Default + Send + Sync + 'static>(&mut self, id: &'static str) {
        self.checks.insert(id, || Box::new(T::default()));
    }

    pub fn create_check(&self, id: &str) -> Option<Box<dyn DoctorCheck + Send + Sync>> {
        self.checks.get(id).map(|factory| factory())
    }

    pub fn all_checks(&self) -> Vec<Box<dyn DoctorCheck + Send + Sync>> {
        self.checks.values().map(|factory| factory()).collect()
    }
}

// Global registry instance
pub static REGISTRY: std::sync::LazyLock<CheckRegistry> =
    std::sync::LazyLock::new(CheckRegistry::new);
