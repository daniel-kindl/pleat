# Signed test plugin

`signed.hex` is a small plugin, `signed.wat` compiled with a manifest for
`example.signed`. It is checked in as bytes, because a signature covers the
exact bytes. minisign 0.11 made the signatures; the test keys no longer exist.

- `signed.minisig`: by the publisher key in `../tests.rs`.
- `other.minisig`: by the other key there.
- `forged.minisig`: `other.minisig` with the publisher's key identifier in
  place of the other key's.
- `legacy.minisig`: by the publisher, not pre-hashed (`minisign -S -l`).

It is for plugin API 0.1. The tests give their host that version, so a new API
needs no new signatures.

To change the plugin, make two new key pairs with `minisign -G -W`, sign with
both, and replace all files and keys together.
