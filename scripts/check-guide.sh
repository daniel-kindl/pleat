#!/usr/bin/env bash
# Follows docs/plugin-guide.md in a clean Ubuntu 22.04 container (AC-023): runs
# the guide's own `sh` blocks, in their order, and checks that they build the
# templates and the samples. The guide's address of Pleat's repository gives the
# last commit of this checkout, so uncommitted changes do not count. Needs
# podman and the network.
#
# Usage: scripts/check-guide.sh <folder>. The folder gets the samples under the
# names that scripts/smoke.sh reads: sdk.wasm, c.wasm and uppercase.so.
set -euo pipefail
out=$(cd "${1:?usage: check-guide.sh <folder for the samples>}" && pwd)
cd "$(dirname "${BASH_SOURCE[0]}")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/built"

git clone --quiet --bare . "$work/pleat.git"
git -C "$work/pleat.git" update-ref refs/heads/main "$(git rev-parse HEAD)"
git -C "$work/pleat.git" symbolic-ref HEAD refs/heads/main

# Every block starts in the same folder, as the guide says.
{
  # shellcheck disable=SC2016 # For the shell in the container.
  printf 'set -euxo pipefail\nsudo() { "$@"; }\n'
  git show HEAD:docs/plugin-guide.md |
    awk '/^```sh$/ { print "cd /work"; inside = 1; next } /^```/ { inside = 0 } inside'
} >"$work/guide.sh"
blocks=$(grep -c '^cd /work$' "$work/guide.sh" || true)
if [[ $blocks -lt 5 ]]; then
  echo "check-guide: the guide has only $blocks sh blocks" >&2
  exit 1
fi
cat >>"$work/guide.sh" <<'END'
cd /work
ls -l hello-rust/target/wasm32-unknown-unknown/release/hello.wasm \
  hello-rust/target/release/libhello.so hello-c/hello.wasm hello-c/hello.so \
  pleat/examples/rust-plugin/target/release/libuppercase.so
cp pleat/examples/rust-plugin/target/wasm32-unknown-unknown/release/uppercase.wasm /built/sdk.wasm
cp pleat/examples/c-plugin/uppercase.wasm /built/c.wasm
cp pleat/examples/c-plugin/uppercase.so /built/uppercase.so
END
cat >"$work/gitconfig" <<'END'
[url "file:///pleat.git"]
  insteadOf = https://github.com/daniel-kindl/pleat
[safe]
  directory = *
END

podman run --rm --security-opt label=disable --workdir /work \
  -e DEBIAN_FRONTEND=noninteractive -e CARGO_NET_GIT_FETCH_WITH_CLI=true \
  -v "$work/pleat.git:/pleat.git:ro" -v "$work/gitconfig:/root/.gitconfig:ro" \
  -v "$work/guide.sh:/guide.sh:ro" -v "$work/built:/built" \
  docker.io/library/ubuntu:22.04 bash /guide.sh
cp "$work/built/"* "$out/"
echo "the guide builds the templates and the samples"
