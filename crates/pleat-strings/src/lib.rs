//! The texts of Pleat that the user reads (R-039a), in one table with a part
//! for each crate that has one. The test in `lint.rs` fails on a text that
//! stands elsewhere in these crates and on one that its crate does not use.
//! `pleat-plugin-api` may have no dependency and `pleat-plugin-sdk` only that
//! one, so each builds the file of its part and `texts.rs` in as modules of its
//! own: one table, whose parts two crates compile themselves. The names in the
//! `plugin.json` files are data of a plugin and are not here.
//!
//! A text with values is a function, so a value cannot be forgotten. What only
//! a developer reads is not here: the log, the lines on standard error and the
//! smoke driver. Nor is a name that is the same in each language, such as the
//! one of an encoding.

#[macro_use]
mod texts;

pub mod config;
pub mod file_explorer;
pub mod files;
pub mod images;
pub mod instance;
pub mod kernel;
#[cfg(test)]
mod lint;
pub mod markdown;
pub mod native;
pub mod os;
pub mod plugin_api;
pub mod plugin_sdk;
pub mod plugins;
pub mod search;
pub mod shell;
pub mod workspace;
