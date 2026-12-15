#!/usr/bin/env bash
# Check the release binary's dynamic dependencies (spec R-001, R-003).
# Linux: no glibc symbol version above 2.35.
# Windows: no Visual C++ runtime DLL (static CRT).
# Usage: scripts/check-linkage.sh <binary>
set -euo pipefail

binary="${1:?usage: check-linkage.sh <binary>}"
host="$(rustc -vV | sed -n 's/^host: //p')"
tools="$(rustc --print sysroot)/lib/rustlib/${host}/bin"

case "$host" in
  *-linux-gnu)
    max_glibc="2.35"
    versions="$("$tools/llvm-readobj" --dyn-syms "$binary" | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sed 's/GLIBC_//' | sort -uV)"
    echo "glibc symbol versions: $(echo "$versions" | tr '\n' ' ')"
    highest="$(printf '%s\n%s\n' "$versions" "$max_glibc" | sort -V | tail -n 1)"
    if [[ "$highest" != "$max_glibc" ]]; then
      echo "error: binary needs glibc $highest; the maximum is $max_glibc" >&2
      exit 1
    fi
    ;;
  *-windows-msvc)
    dlls="$("$tools/llvm-readobj.exe" --coff-imports "$binary" | sed -n 's/^ *Name: //p' | sort -u)"
    echo "imported DLLs: $(echo "$dlls" | tr '\n' ' ')"
    if grep -iqE '^(vcruntime|msvcp)' <<< "$dlls"; then
      echo "error: binary imports the Visual C++ runtime; link the CRT statically" >&2
      exit 1
    fi
    ;;
  *)
    echo "error: unsupported host $host" >&2
    exit 1
    ;;
esac
echo "linkage ok"
