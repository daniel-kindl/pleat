//! Adds a manifest to a compiled sample, for the tests and the
//! `sample-wasm` example.

/// `wasm` with a last custom section `pleat.manifest.v1` that holds
/// `content`.
pub fn with_section(mut wasm: Vec<u8>, content: &[u8]) -> Vec<u8> {
    let name = b"pleat.manifest.v1";
    let mut section = leb128(name.len());
    section.extend_from_slice(name);
    section.extend_from_slice(content);
    wasm.push(0);
    wasm.extend(leb128(section.len()));
    wasm.extend(section);
    wasm
}

/// The manifest blob that holds `json` (`docs/abi/v1.md`, section 7.12).
pub fn blob(json: &str) -> Vec<u8> {
    let word = |value: usize| u32::try_from(value).unwrap_or(u32::MAX).to_le_bytes();
    let mut blob = b"PLMD\x01\0\0\0".to_vec();
    blob.extend(word(24 + json.len()));
    blob.extend(word(0));
    blob.extend(word(24));
    blob.extend(word(json.len()));
    blob.extend_from_slice(json.as_bytes());
    blob
}

fn leb128(mut value: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = u8::try_from(value & 0x7f).unwrap_or(0);
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}
