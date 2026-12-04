//! Configuration for `ins pass`, stored in `~/.config/instant/pass.toml`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::common::config::DocumentedConfig;
use crate::common::paths;
use crate::documented_config;

/// Seconds a copied secret stays on the clipboard before it is cleared.
pub(super) const DEFAULT_CLIPBOARD_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PassConfig {
    /// Seconds to wait before clearing a copied secret from the clipboard.
    /// `0` keeps the secret until something else is copied.
    pub clipboard_timeout_secs: u64,
}

impl Default for PassConfig {
    fn default() -> Self {
        Self {
            clipboard_timeout_secs: DEFAULT_CLIPBOARD_TIMEOUT_SECS,
        }
    }
}

documented_config!(
    PassConfig,
    clipboard_timeout_secs,
    "Seconds before a copied secret is cleared from the clipboard; 0 keeps it until something else is copied",
);

impl PassConfig {
    pub fn load() -> Result<Self> {
        <Self as DocumentedConfig>::load_from_path_documented(Self::config_path()?)
            .context("loading pass config")
    }

    pub fn config_path() -> Result<PathBuf> {
        Ok(paths::instant_config_dir()?.join("pass.toml"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_to_clearing_the_clipboard() {
        assert_eq!(
            PassConfig::default().clipboard_timeout_secs,
            DEFAULT_CLIPBOARD_TIMEOUT_SECS
        );
    }

    #[test]
    fn reads_a_configured_timeout() {
        let config: PassConfig = toml::from_str("clipboard_timeout_secs = 5").unwrap();
        assert_eq!(config.clipboard_timeout_secs, 5);
    }

    #[test]
    fn missing_fields_fall_back_to_the_default() {
        let config: PassConfig = toml::from_str("").unwrap();
        assert_eq!(
            config.clipboard_timeout_secs,
            DEFAULT_CLIPBOARD_TIMEOUT_SECS
        );
    }

    #[test]
    fn zero_disables_clearing() {
        let config: PassConfig = toml::from_str("clipboard_timeout_secs = 0").unwrap();
        assert_eq!(config.clipboard_timeout_secs, 0);
    }
}
