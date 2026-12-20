//! Dependency probe types.
//!
//! Probes determine whether a dependency is available on the system and, when
//! the probe identifies an executable, how to invoke it. Probes are evaluated
//! in declaration order so callers can prefer native tools over fallbacks.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use duct::cmd;

/// A resolved way to invoke an installed tool.
///
/// This is a program plus any fixed argument prefix, not a shell command
/// string. Callers append their own arguments and environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedCommand {
    program: PathBuf,
    args_prefix: Vec<OsString>,
}

impl ResolvedCommand {
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
            args_prefix: Vec::new(),
        }
    }

    pub fn with_arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args_prefix.push(arg.into());
        self
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args_prefix.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn program(&self) -> &Path {
        &self.program
    }

    pub fn args_prefix(&self) -> &[OsString] {
        &self.args_prefix
    }

    /// Build a standard-library command with the fixed argument prefix applied.
    pub fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.args(&self.args_prefix);
        command
    }
}

impl fmt::Display for ResolvedCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.program().display())?;
        for arg in self.args_prefix() {
            write!(f, " {}", arg.to_string_lossy())?;
        }
        Ok(())
    }
}

/// Result of evaluating one probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub installed: bool,
    pub command: Option<ResolvedCommand>,
}

impl ProbeResult {
    fn missing() -> Self {
        Self {
            installed: false,
            command: None,
        }
    }

    fn installed(command: Option<ResolvedCommand>) -> Self {
        Self {
            installed: true,
            command,
        }
    }
}

/// A probe for determining whether a dependency is available on the system.
///
/// Probes are ordered by preference. A dependency is considered installed when
/// any probe succeeds; command resolution uses the first successful probe that
/// can describe how to run the tool.
#[derive(Debug, Clone, Copy)]
pub enum DependencyProbe {
    /// Succeeds when `which <program>` resolves and yields that executable.
    WhichSucceeds(&'static str),
    /// Succeeds when the given path exists.
    FileExists(&'static str),
    /// Succeeds when the command exits with status 0.
    CommandSucceeds {
        program: &'static str,
        args: &'static [&'static str],
    },
    /// Succeeds when a Flatpak application is installed and yields
    /// `flatpak run [--command=<command>] <app_id>`.
    FlatpakApp {
        app_id: &'static str,
        command: Option<&'static str>,
    },
    /// Succeeds when a MISE-managed tool is installed and resolves the
    /// executable through `mise which <binary>`.
    MiseTool { binary: &'static str },
}

impl DependencyProbe {
    pub fn probe(self) -> ProbeResult {
        match self {
            DependencyProbe::WhichSucceeds(program) => match which::which(program) {
                Ok(path) => ProbeResult::installed(Some(ResolvedCommand::new(path))),
                Err(_) => ProbeResult::missing(),
            },
            DependencyProbe::FileExists(path) => {
                if Path::new(path).exists() {
                    ProbeResult::installed(None)
                } else {
                    ProbeResult::missing()
                }
            }
            DependencyProbe::CommandSucceeds { program, args } => {
                let installed = cmd(program, args).stdout_null().stderr_null().run().is_ok();
                ProbeResult {
                    installed,
                    command: None,
                }
            }
            DependencyProbe::FlatpakApp { app_id, command } => {
                let Ok(flatpak) = which::which("flatpak") else {
                    return ProbeResult::missing();
                };
                let installed = Command::new(&flatpak)
                    .args(["info", app_id])
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success());
                if !installed {
                    return ProbeResult::missing();
                }

                let mut resolved = ResolvedCommand::new(flatpak).with_args(["run"]);
                if let Some(command) = command {
                    resolved = resolved.with_arg(format!("--command={command}"));
                }
                resolved = resolved.with_arg(app_id);
                ProbeResult::installed(Some(resolved))
            }
            DependencyProbe::MiseTool { binary } => {
                let Some(mise) = crate::common::package::mise_binary() else {
                    return ProbeResult::missing();
                };
                let output = match Command::new(&mise).args(["which", binary]).output() {
                    Ok(output) if output.status.success() => output,
                    _ => return ProbeResult::missing(),
                };
                let path = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
                if !path.is_absolute() || !path.is_file() {
                    return ProbeResult::missing();
                }
                ProbeResult::installed(Some(ResolvedCommand::new(path)))
            }
        }
    }

    pub fn run(self) -> bool {
        self.probe().installed
    }

    pub fn can_resolve_command(self) -> bool {
        matches!(
            self,
            DependencyProbe::WhichSucceeds(_)
                | DependencyProbe::FlatpakApp { .. }
                | DependencyProbe::MiseTool { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_executable(path: &Path, content: &str) {
        std::fs::write(path, content).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn resolved_command_applies_argument_prefix() {
        let resolved = ResolvedCommand::new("flatpak")
            .with_args(["run", "--command=flameshot"])
            .with_arg("org.flameshot.Flameshot");

        assert_eq!(resolved.program(), Path::new("flatpak"));
        assert_eq!(
            resolved.args_prefix(),
            [
                OsString::from("run"),
                OsString::from("--command=flameshot"),
                OsString::from("org.flameshot.Flameshot"),
            ]
        );
        assert_eq!(
            resolved.to_string(),
            "flatpak run --command=flameshot org.flameshot.Flameshot"
        );
    }

    #[test]
    #[serial_test::serial]
    fn mise_tool_probe_resolves_binary_through_mise() {
        let temp = tempfile::tempdir().unwrap();
        let bin_dir = temp.path().join("bin");
        std::fs::create_dir_all(&bin_dir).unwrap();
        let tool = temp.path().join("umu-run");
        write_executable(&tool, "#!/bin/sh\nexit 0\n");
        let mise = bin_dir.join("mise");
        write_executable(
            &mise,
            &format!(
                "#!/bin/sh\nif [ \"$1\" = which ]; then echo '{}'; exit 0; fi\nexit 1\n",
                tool.display()
            ),
        );
        let _guard = crate::dot::test_util::EnvGuard::set("PATH", &bin_dir);

        let result = DependencyProbe::MiseTool { binary: "umu-run" }.probe();

        assert!(result.installed);
        assert_eq!(
            result.command.as_ref().map(|command| command.program()),
            Some(tool.as_path())
        );
    }

    #[test]
    #[serial_test::serial]
    fn mise_tool_probe_rejects_missing_mise() {
        let temp = tempfile::tempdir().unwrap();
        let _path = crate::dot::test_util::EnvGuard::set("PATH", temp.path());
        let _home = crate::dot::test_util::EnvGuard::set("HOME", temp.path());

        assert!(!DependencyProbe::MiseTool { binary: "umu-run" }.run());
    }
}
