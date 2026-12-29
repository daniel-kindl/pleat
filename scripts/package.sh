#!/usr/bin/env bash
# Builds the portable archive of Pleat for this system from a checkout: the
# program, the bundled plugins, a pleat.toml under which they run, the license and
# the ones of others (spec R-001, R-002, R-043, R-045). Needs the target
# wasm32-unknown-unknown, which rust-toolchain.toml names.
#
# Usage: scripts/package.sh <folder>, for example target/release/dist
# The folder gets pleat-<version>-<system>-x64.tar.gz, or .zip on Windows, with
# one folder of the same name in it. On Linux the same files of the same commit
# give the same archive.
#
# The folder of the archive has release-manifest.toml with the SHA-256 of its
# files. With PLEAT_SIGNING_KEY, the path of the owner's minisign secret key, it
# is signed: minisign asks for the password (docs/trust/README.md).
set -euo pipefail
out=${1:?usage: package.sh <folder>}
mkdir -p "$out"
out=$(cd "$out" && pwd)
# Before the build, and absolute, as the script changes the folder.
key=${PLEAT_SIGNING_KEY:-}
if [[ -n $key ]]; then
  if ! command -v minisign >/dev/null; then
    echo "package: PLEAT_SIGNING_KEY is set, but there is no minisign" >&2
    exit 1
  fi
  if [[ ! -f $key ]]; then
    echo "package: PLEAT_SIGNING_KEY names no file" >&2
    exit 1
  fi
  key=$(cd "$(dirname "$key")" && pwd)/$(basename "$key")
fi
cd "$(dirname "${BASH_SOURCE[0]}")/.."
case "$(uname -s)" in
  MINGW* | MSYS* | CYGWIN*) system=windows program=pleat.exe archive=zip ;;
  *) system=linux program=pleat archive=tar.gz ;;
esac
if [[ $(uname -m) != x86_64 ]]; then
  echo "package: only x64 is supported (spec R-003)" >&2
  exit 1
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# The whole workspace, as CI builds it: the features of the dependencies are
# then the ones of the tested program.
cargo build --workspace --release --locked
version=$(cargo metadata --no-deps --offline --locked --format-version 1 |
  sed -n 's/.*"name":"pleat","version":"\([^"]*\)".*/\1/p')
name=pleat-${version:?package: no version}-$system-x64
folder=$work/$name
mkdir -p "$folder/plugins"
cp "${CARGO_TARGET_DIR:-target}/release/$program" LICENSE "$folder/"
scripts/build-plugins.sh "$folder/plugins"
# The manifest must not name a commit for files that are not of it.
commit=$(git rev-parse HEAD)
[[ -z $(git status --porcelain) ]] || commit=$commit-dirty
cargo run --quiet --locked -p pleat-package -- "$folder" "$commit"
if [[ -n $key ]]; then
  # A comment of its own: the one of minisign has the time, so that the same
  # files would not give the same archive.
  # -H: the signature of the hash, which older versions of minisign do not make
  # by default, and Pleat accepts no other.
  minisign -S -H -s "$key" -m "$folder/release-manifest.toml" -t "pleat $version $system-x64"
  # A signature that the built Pleat would refuse must not leave here.
  if [[ -f docs/trust/release-key.pub ]]; then
    minisign -V -q -p docs/trust/release-key.pub -m "$folder/release-manifest.toml"
  fi
else
  echo "package: PLEAT_SIGNING_KEY is not set, so the release manifest is not signed" >&2
fi

rm -f "$out/$name.$archive"
if [[ $system == windows ]]; then
  # The tar of Windows writes zip files; the one of Git Bash does not.
  (cd "$work" && "$SYSTEMROOT/System32/tar.exe" -a -c -f "$name.zip" "$name")
  mv "$work/$name.zip" "$out/"
else
  chmod -R u=rwX,go=rX "$folder"
  time=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct)}
  tar -C "$work" --sort=name --mtime="@$time" --owner=0 --group=0 \
    --numeric-owner --format=gnu -c "$name" | gzip -n -9 >"$out/$name.tar.gz"
fi
echo "$out/$name.$archive"
find "$folder" -type f -printf '%s %P\n' | sort -k 2 |
  awk '{ print; total += $1 } END { print total, "in all" }'
