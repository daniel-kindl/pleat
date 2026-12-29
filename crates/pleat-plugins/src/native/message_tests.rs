//! Apart from the other tests of native code, which compile whole plugins and
//! so are not part of a quick run.

use super::tests::run_fixture;

#[test]
fn a_native_plugin_gets_a_message_that_just_fits_its_buffer() {
    assert_eq!(run_fixture(46), (Ok(()), "abc".to_owned()));
}
