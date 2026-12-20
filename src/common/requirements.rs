//! Package requirement test types.
//!
//! This module contains types for verifying package installation.

use duct::cmd;
use std::path::Path;

/// Tests for determining whether a dependency is available on the system.
#[derive(Debug, Clone, Copy)]
pub enum DependencyProbe {
    /// Succeeds when `which <program>` resolves.
    WhichSucceeds(&'static str),
    /// Succeeds when the given path exists.
    FileExists(&'static str),
    /// Succeeds when the command exits with status 0.
    CommandSucceeds {
        program: &'static str,
        args: &'static [&'static str],
    },
}

impl DependencyProbe {
    pub fn run(self) -> bool {
        match self {
            DependencyProbe::WhichSucceeds(program) => which::which(program).is_ok(),
            DependencyProbe::FileExists(path) => Path::new(path).exists(),
            DependencyProbe::CommandSucceeds { program, args } => {
                cmd(program, args).stdout_null().stderr_null().run().is_ok()
            }
        }
    }
}
