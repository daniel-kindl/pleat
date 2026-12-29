use super::take_length;

#[test]
fn a_length_has_up_to_32_bits() {
    let mut rest: &[u8] = &[0xff, 0xff, 0xff, 0xff, 0x0f, 7];
    assert_eq!(take_length(&mut rest), Some(u32::MAX));
    assert_eq!(rest, [7]);
    assert_eq!(take_length(&mut &[0x80, 0x80, 0x80, 0x80, 0x10][..]), None);
    assert_eq!(
        take_length(&mut &[0xff, 0xff, 0xff, 0xff, 0x8f, 0][..]),
        None
    );
}
