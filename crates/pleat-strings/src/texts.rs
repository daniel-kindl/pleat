//! The macro that makes the texts of a part of the table. `pleat-strings`,
//! `pleat-plugin-api` and `pleat-plugin-sdk` build this file in.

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
