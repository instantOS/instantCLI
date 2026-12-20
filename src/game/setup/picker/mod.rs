//! Set Up Games: one live menu over local discovery and repository histories.
//!
//! - [`model`] collects source data, matches histories, and builds menu frames.
//! - [`sort`] defines the order in which arriving games are listed.
//! - [`view`] renders the live menu and the follow-up choosers.
//! - [`actions`] mutates configuration after a choice.
//! - [`session`] wires the browse loop and per-action flow.

mod actions;
mod model;
mod session;
mod sort;
mod view;

#[cfg(test)]
mod tests;

pub(super) use session::{resolve_launch_only, run};
