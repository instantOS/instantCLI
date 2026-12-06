//! Set Up Games: one live menu over local discovery and repository histories.
//!
//! - [`model`] collects source data, matches histories, and builds menu frames.
//! - [`view`] renders the live menu and the follow-up choosers.
//! - [`actions`] mutates configuration after a choice.
//! - [`session`] wires the browse loop and per-action flow.

mod actions;
mod model;
mod session;
mod view;

#[cfg(test)]
mod tests;

pub(super) use session::{resolve_launch_only, run};
