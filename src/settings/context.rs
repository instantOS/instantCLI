use std::process::Command;

use anyhow::{Result, bail};
use duct::cmd;
use sudo::RunningAs;

use crate::menu_utils::FzfWrapper;
use crate::ui::prelude::*;

use super::store::{
    BoolSettingKey, IntSettingKey, OptionalStringSettingKey, SettingsStore, StringSettingKey,
};

#[derive(Debug)]
pub struct SettingsContext {
    store: SettingsStore,
    dirty: bool,
    debug: bool,
    privileged: bool,
    no_notifications: bool,
}

impl SettingsContext {
    pub fn new(store: SettingsStore, debug: bool, privileged_flag: bool) -> Self {
        let mut ctx = Self {
            store,
            dirty: false,
            debug,
            privileged: privileged_flag || matches!(sudo::check(), RunningAs::Root),
            no_notifications: false,
        };

        ctx.sync_external_states();
        ctx
    }

    pub fn new_with_notifications_disabled(
        store: SettingsStore,
        debug: bool,
        privileged_flag: bool,
    ) -> Self {
        let mut ctx = Self {
            store,
            dirty: false,
            debug,
            privileged: privileged_flag || matches!(sudo::check(), RunningAs::Root),
            no_notifications: true,
        };

        ctx.sync_external_states();
        ctx
    }

    pub fn debug(&self) -> bool {
        self.debug
    }

    pub fn is_privileged(&self) -> bool {
        self.privileged
    }

    /// A failed read must not turn a toggle into a write based on a guessed default.
    pub fn current_toggle(&self, key: BoolSettingKey) -> Result<bool> {
        if let Some(field) = super::instantwm::field(key.key) {
            return Ok(super::instantwm::read(field)?
                .as_bool()
                .unwrap_or(key.default));
        }
        Ok(self.bool(key))
    }

    pub fn bool(&self, key: BoolSettingKey) -> bool {
        if let Some(field) = super::instantwm::field(key.key) {
            return super::instantwm::display_value(field)
                .as_bool()
                .unwrap_or(key.default);
        }

        if let Some(source) = key.source() {
            match source.current() {
                Ok(value) => value,
                Err(err) => {
                    emit(
                        Level::Warn,
                        "settings.state.read_failed",
                        &format!(
                            "{} Failed to read state for '{}': {err}",
                            char::from(NerdFont::Warning),
                            key.key
                        ),
                        None,
                    );
                    self.store.bool(key)
                }
            }
        } else {
            self.store.bool(key)
        }
    }

    pub fn set_bool(&mut self, key: BoolSettingKey, value: bool) {
        // If this key has an external source, apply to the external system
        // and do NOT persist to settings.toml (external system is source of truth)
        if let Some(source) = key.source() {
            if let Err(err) = source.apply(value) {
                emit(
                    Level::Warn,
                    "settings.state.apply_failed",
                    &format!(
                        "{} Failed to apply state for '{}': {err}",
                        char::from(NerdFont::Warning),
                        key.key
                    ),
                    None,
                );
            }
            // Note: We don't mark dirty - external system manages this state
            return;
        }

        // Internal setting - persist to store
        if self.store.bool(key) != value {
            self.store.set_bool(key, value);
            self.dirty = true;
        }
    }

    pub fn string(&self, key: StringSettingKey) -> String {
        if let Some(field) = super::instantwm::field(key.key) {
            return super::instantwm::display_value(field)
                .as_str()
                .unwrap_or(key.default)
                .to_owned();
        }

        if let Some(source) = key.source() {
            match source.current() {
                Ok(value) => value,
                Err(err) => {
                    emit(
                        Level::Warn,
                        "settings.state.read_failed",
                        &format!(
                            "{} Failed to read state for '{}': {err}",
                            char::from(NerdFont::Warning),
                            key.key
                        ),
                        None,
                    );
                    self.store.string(key)
                }
            }
        } else {
            self.store.string(key)
        }
    }

    pub fn set_string(&mut self, key: StringSettingKey, value: &str) {
        // If this key has an external source, apply to the external system
        // and do NOT persist to settings.toml (external system is source of truth)
        if let Some(source) = key.source() {
            if let Err(err) = source.apply(value) {
                emit(
                    Level::Warn,
                    "settings.state.apply_failed",
                    &format!(
                        "{} Failed to apply state for '{}': {err}",
                        char::from(NerdFont::Warning),
                        key.key
                    ),
                    None,
                );
            }
            // Note: We don't mark dirty - external system manages this state
            return;
        }

        // Internal setting - persist to store
        if self.store.string(key) != value {
            self.store.set_string(key, value);
            self.dirty = true;
        }
    }

    pub fn int(&self, key: IntSettingKey) -> i64 {
        if let Some(field) = super::instantwm::field(key.key) {
            return super::instantwm::display_value(field)
                .as_i64()
                .unwrap_or(key.default);
        }

        self.store.int(key)
    }

    pub fn set_int(&mut self, key: IntSettingKey, value: i64) {
        if self.store.int(key) != value {
            self.store.set_int(key, value);
            self.dirty = true;
        }
    }

    pub fn optional_string(&self, key: OptionalStringSettingKey) -> Option<String> {
        self.store.optional_string(key)
    }

    pub fn set_optional_string<S: Into<String>>(
        &mut self,
        key: OptionalStringSettingKey,
        value: Option<S>,
    ) {
        self.store.set_optional_string(key, value);
        self.dirty = true;
    }

    pub fn contains(&self, key: &str) -> bool {
        super::instantwm::field(key).is_some() || self.store.contains(key)
    }

    fn sync_external_states(&mut self) {
        // External state is no longer synced to the store.
        // External systems (systemd, gsettings) are the source of truth.
        // Getters read from external sources on-demand.
        // This prevents stale cached values from being persisted to settings.toml.
    }

    /// Refresh and return the current value from an external source.
    /// Does NOT write to the store - external systems are the source of truth.
    pub fn refresh_bool_source(&mut self, key: BoolSettingKey) -> Result<bool> {
        if let Some(source) = key.source() {
            match source.current() {
                Ok(value) => Ok(value),
                Err(err) => {
                    emit(
                        Level::Warn,
                        "settings.state.refresh_failed",
                        &format!(
                            "{} Failed to refresh state for '{}': {err}",
                            char::from(NerdFont::Warning),
                            key.key
                        ),
                        None,
                    );
                    Ok(self.store.bool(key))
                }
            }
        } else {
            Ok(self.bool(key))
        }
    }

    /// Refresh and return the current value from an external source.
    /// Does NOT write to the store - external systems are the source of truth.
    pub fn refresh_string_source(&mut self, key: StringSettingKey) -> Result<String> {
        if let Some(source) = key.source() {
            match source.current() {
                Ok(value) => Ok(value),
                Err(err) => {
                    emit(
                        Level::Warn,
                        "settings.state.refresh_failed",
                        &format!(
                            "{} Failed to refresh state for '{}': {err}",
                            char::from(NerdFont::Warning),
                            key.key
                        ),
                        None,
                    );
                    Ok(self.store.string(key))
                }
            }
        } else {
            Ok(self.string(key))
        }
    }

    pub fn persist(&mut self) -> Result<()> {
        if self.dirty {
            self.store.save()?;
            self.dirty = false;
        }
        Ok(())
    }

    pub fn notify(&self, summary: &str, body: &str) {
        if self.no_notifications {
            // Skip notifications entirely when no_notifications is true
            return;
        }

        if self.debug {
            let message = format!("{} {summary}: {body}", char::from(NerdFont::Info));
            emit(Level::Debug, "settings.notify", &message, None);
            return;
        }

        let result = cmd!("notify-send", summary, body).run();
        if let Err(err) = result {
            let message = format!(
                "{} Failed to send notification: {err}",
                char::from(NerdFont::Warning)
            );
            emit(Level::Debug, "settings.notify.error", &message, None);
        }
    }

    pub fn show_message(&self, message: &str) {
        // Best-effort; user feedback in TUI context
        let _ = FzfWrapper::message(message);
    }

    pub fn emit_success(&self, code: &str, message: &str) {
        emit(
            Level::Success,
            code,
            &format!("{} {message}", char::from(NerdFont::Check)),
            None,
        );
    }

    pub fn emit_info(&self, code: &str, message: &str) {
        emit(
            Level::Info,
            code,
            &format!("{} {message}", char::from(NerdFont::Info)),
            None,
        );
    }

    pub fn emit_unsupported(&self, code: &str, message: &str) {
        self.emit_info(code, message);
        self.show_message(message);
    }

    pub fn emit_failure(&self, code: &str, message: &str) {
        emit(Level::Warn, code, message, None);
        self.show_message(message);
    }

    pub fn run_command_as_root<I, S>(&self, program: S, args: I) -> Result<()>
    where
        I: IntoIterator,
        I::Item: AsRef<std::ffi::OsStr>,
        S: AsRef<std::ffi::OsStr>,
    {
        let program_os = program.as_ref().to_owned();
        let status = self.command_as_root(&program_os, args).status()?;

        if !status.success() {
            bail!(
                "command {:?} failed with status {:?}",
                program_os,
                status.code()
            );
        }

        Ok(())
    }

    /// Builds the `Command` for a root operation: the program itself when
    /// already privileged, otherwise the program wrapped in sudo.
    pub fn command_as_root<I, S>(&self, program: S, args: I) -> Command
    where
        I: IntoIterator,
        I::Item: AsRef<std::ffi::OsStr>,
        S: AsRef<std::ffi::OsStr>,
    {
        let mut command = if self.privileged {
            Command::new(program.as_ref())
        } else {
            let mut command = Command::new("/usr/bin/sudo");
            command.arg("--").arg(program.as_ref());
            command
        };
        command.args(args);
        command
    }
}
