//! What the API documentation says about the extension points (AC-016).

/// The source of the documentation of the crate.
const LIBRARY: &str = include_str!("../src/lib.rs");

#[test]
fn the_documentation_names_the_point_that_is_not_available() {
    let sentence = "//! Not planned for the first release: rendered editing inside the text.\n";
    assert!(LIBRARY.contains(sentence));
}
