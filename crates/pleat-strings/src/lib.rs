//! The texts of Pleat that the user reads (R-039a), in one table with a part
//! for each crate that has one. The test in `lint.rs` fails on a text that
//! stands elsewhere in these crates and on one that its crate does not use.
//! The reasons of `pleat-plugin-api` and `pleat-kernel` are not here yet.
//!
//! A text with values is a function, so a value cannot be forgotten. What only
//! a developer reads is not here: the log, the lines on standard error and the
//! smoke driver. Nor is a name that is the same in each language, such as the
//! one of an encoding.

/// `NAME = "text";` is a constant and `name(value) = "text with {value}";` is a
/// function.
macro_rules! texts {
    ($($name:ident $(($($value:ident),+))? = $text:literal;)*) => {
        $(texts!(@ $name $(($($value),+))? $text);)*
    };
    (@ $name:ident $text:literal) => {
        /// A text of the table.
        pub const $name: &str = $text;
    };
    (@ $name:ident ($($value:ident),+) $text:literal) => {
        /// A text of the table with its values.
        #[must_use]
        pub fn $name($($value: &dyn std::fmt::Display),+) -> String {
            format!($text)
        }
    };
}

pub mod config;
pub mod files;
pub mod images;
pub mod instance;
#[cfg(test)]
mod lint;
pub mod native;
pub mod plugins;
pub mod shell;
