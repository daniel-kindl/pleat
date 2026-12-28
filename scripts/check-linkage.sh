#!/usr/bin/env bash
# Check the release binary's dynamic dependencies (spec R-001, R-003).
# Linux: only the libraries that R-003 lists, and no glibc symbol version above
# 2.35. What Pleat loads while it runs, as the Vulkan loader, is not seen here.
# Windows: only DLLs that a new Windows 11 has, so no Visual C++ runtime (static
# CRT).
# Usage: scripts/check-linkage.sh <binary>
#        scripts/check-linkage.sh --names <linux|windows> <name>..., for the tests
set -euo pipefail

# Fails if one of the names, one on a line, is not a library that R-003 allows.
# Look a new DLL up in the documentation of Windows before it comes in here.
known() {
  local system="$1" names="$2" allowed others
  case "$system" in
    linux) allowed='libc.so.6 libm.so.6 libdl.so.2 libpthread.so.0 librt.so.1 ld-linux-x86-64.so.2
      libgcc_s.so.1 libvulkan.so.1 libxkbcommon.so.0 libxkbcommon-x11.so.0 libwayland-client.so.0
      libX11.so.6 libX11-xcb.so.1 libxcb.so.1 libfontconfig.so.1 libfreetype.so.6' ;;
    windows)
      allowed='api-ms-win-core-synch-l1-2-0.dll api-ms-win-core-winrt-error-l1-1-0.dll
      api-ms-win-core-winrt-l1-1-0.dll api-ms-win-shcore-scaling-l1-1-1.dll advapi32.dll
      bcryptprimitives.dll combase.dll comctl32.dll d3d11.dll dcomp.dll dwmapi.dll dwrite.dll dxgi.dll
      gdi32.dll icuuc.dll imm32.dll kernel32.dll ntdll.dll ole32.dll oleaut32.dll shell32.dll
      uiautomationcore.dll user32.dll userenv.dll winmm.dll'
      # Windows does not tell the case of a name.
      names="${names,,}"
      ;;
    *)
      echo "error: unknown system $system" >&2
      return 1
      ;;
  esac
  if others="$(grep -vxFf <(tr -s ' ' '\n' <<< "$allowed") <<< "$names")"; then
    echo "error: not a library that R-003 allows: $(echo "$others" | tr '\n' ' ')" >&2
    return 1
  fi
}

if [[ "${1:-}" == --names ]]; then
  system="${2:?usage: check-linkage.sh --names <linux|windows> <name>...}"
  shift 2
  known "$system" "$(printf '%s\n' "$@")"
  exit
fi

binary="${1:?usage: check-linkage.sh <binary>}"
host="$(rustc -vV | sed -n 's/^host: //p')"
tools="$(rustc --print sysroot)/lib/rustlib/${host}/bin"

case "$host" in
  *-linux-gnu)
    libraries="$("$tools/llvm-readobj" --needed-libs "$binary" | sed -n '/^NeededLibraries \[/,/^\]/s/^  *//p')"
    if ! grep -q '^libc\.so\.6$' <<< "$libraries"; then
      echo "error: no libc in the needed libraries; the llvm-readobj output format may have changed" >&2
      exit 1
    fi
    echo "needed libraries: $(echo "$libraries" | tr '\n' ' ')"
    known linux "$libraries"
    max_glibc="2.35"
    versions="$("$tools/llvm-readobj" --dyn-syms "$binary" | { grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' || true; } | sed 's/GLIBC_//' | sort -uV)"
    if [[ -z "$versions" ]]; then
      echo "error: no glibc symbol versions found; the llvm-readobj output format may have changed" >&2
      exit 1
    fi
    echo "glibc symbol versions: $(echo "$versions" | tr '\n' ' ')"
    highest="$(printf '%s\n%s\n' "$versions" "$max_glibc" | sort -V | tail -n 1)"
    if [[ "$highest" != "$max_glibc" ]]; then
      echo "error: binary needs glibc $highest; the maximum is $max_glibc" >&2
      exit 1
    fi
    ;;
  *-windows-msvc)
    dlls="$("$tools/llvm-readobj.exe" --coff-imports "$binary" | tr -d '\r' | sed -n 's/^ *Name: //p' | sort -u)"
    if [[ -z "$dlls" ]]; then
      echo "error: no imported DLLs found; the llvm-readobj output format may have changed" >&2
      exit 1
    fi
    echo "imported DLLs: $(echo "$dlls" | tr '\n' ' ')"
    if grep -iqE '^(vcruntime|msvcp|msvcr|concrt|vcomp)' <<< "$dlls"; then
      echo "error: binary imports the Visual C++ runtime; link the CRT statically" >&2
      exit 1
    fi
    known windows "$dlls"
    ;;
  *)
    echo "error: unsupported host $host" >&2
    exit 1
    ;;
esac
echo "linkage ok"
