# Release signatures

Each release of Pleat has a `release-manifest.toml` with the SHA-256 of files,
and next to it `release-manifest.toml.minisig`, its
[minisign](https://jedisct1.github.io/minisign/) signature with the release key
(spec R-038a):

- in each portable archive, for each file in it but `pleat.toml`, which is yours
  to change, and the two files themselves;
- on the release page, for each archive.

The public key is `release-key.pub` in this folder. **It does not exist yet**:
no release has been made. Until then a build has no release key, and
`pleat --verify` says so.

## Check a download

Get the public key from this folder in the repository, not from the archive. The
release page shows it too, so compare the two. The key is its own fingerprint: the
line of 56 characters that begins with `RW`.

The stronger check uses only minisign. Download the archive,
`release-manifest.toml` and `release-manifest.toml.minisig` from the release
page, and:

```sh
minisign -V -P <the key> -m release-manifest.toml
sha256sum <the archive>   # Windows: Get-FileHash <the archive>
```

minisign must say that the signature is verified, and the SHA-256 must be the
one that the manifest has for the archive. The same works for the manifest in an
unpacked archive: it lists the files.

In the folder of Pleat, `pleat --verify` checks the signature and then each
listed file, without a network. It names each file that differs or is missing,
and each entry of `plugins/` that the release does not have, and ends with 0
only if each listed file is as signed. It does not look at `pleat.toml` or at
other files that the release does not have. It finds damage and changes to the
files, but **a program that somebody replaced can say what it likes about
itself**. Only minisign with a key that you got elsewhere rules that out.

## For the owner

### Make the key, once

```sh
minisign -G -p docs/trust/release-key.pub -s <outside the repository>/pleat-release.key
```

With minisign 2, add `-E`: its keys are of another kind by default, which Pleat
refuses. Choose a password. Keep the secret key and the password offline, with a
backup; never in the repository, in CI or in a message. Commit
`release-key.pub`: each build from then on has the key, without a change to the
code. Publish the key line on each release page too.

### Sign a release

On each system, from a clean checkout of the release commit, build the archive
with the key. minisign asks for the password, and the script checks the
signature against `release-key.pub`:

```sh
PLEAT_SIGNING_KEY=<path>/pleat-release.key scripts/package.sh <folder>
```

Then put the archives of all systems in one folder, write the manifest of the
release page and sign it:

```sh
cargo run --locked -p pleat-package -- --release <folder> <commit>
minisign -S -H -s <path>/pleat-release.key -m <folder>/release-manifest.toml
```

Upload the archives, `release-manifest.toml` and
`release-manifest.toml.minisig`.

### Change the key

The old key signs the new one, so that who trusts the old key can follow:

```sh
minisign -G -p new-release-key.pub -s <outside the repository>/pleat-release-2.key
minisign -S -s <path>/pleat-release.key -m new-release-key.pub -t "Pleat: the next release key"
```

Replace `release-key.pub` with the new file, and commit the signature of the old
key next to it as `release-key.pub.minisig`. Publish both on the release page. A
user checks them with the old key file:
`minisign -V -p <old release-key.pub> -m release-key.pub`. Each release before
the change stays signed with the old key, and its `pleat --verify` keeps that
one. If the old key is lost or stolen, its signature proves nothing: say so on
the release page and in the repository.
