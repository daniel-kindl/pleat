# Signed test manifests

`good.toml` is a release manifest for three small files, which `../tests.rs`
writes. `format.toml`, `malformed.toml` and `parent.toml` are what Pleat must
refuse although the signature holds. They are checked in as they are, because a
signature covers the exact bytes.

minisign 2.0.1 made the signatures, with two new Ed25519 key pairs whose secret keys
no longer exist:

- `good.minisig`, `format.minisig`, `malformed.minisig`, `parent.minisig`: by
  the release key in `../tests.rs`.
- `other.minisig`: `good.toml` by the other key there.
- `legacy.minisig`: `good.toml` by the release key, not pre-hashed (`-l`).

The test keys are never the pinned key of a build: that one comes from
`docs/trust/release-key.pub`, and a test refuses a test key there.

To change a manifest, make both keys again and sign all of them, then replace
the keys in `../tests.rs`:

```sh
for k in release other; do minisign -G -E -W -p $k.pub -s $k.key; done
for m in good format malformed parent; do
  minisign -S -s release.key -m $m.toml -x $m.minisig -t "pleat test fixture"
done
minisign -S -s other.key -m good.toml -x other.minisig -t "pleat test fixture"
minisign -S -l -s release.key -m good.toml -x legacy.minisig -t "pleat test fixture"
```

`-E` is for minisign 2, whose keys are of another kind by default; leave it out
with minisign 0.x. `minisign -V -P <release key> -m good.toml -x good.minisig`
accepts, and it refuses a changed `good.toml` and `other.minisig` (AC-038a).
