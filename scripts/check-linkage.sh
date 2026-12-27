#!/usr/bin/env bash
# Check the release binary's dynamic dependencies (spec R-001, R-003).
# Linux: only the libraries that R-003 lists, and no glibc symbol version above
# 2.35. What Pleat loads while it runs, as the Vulkan loader, is not seen here.
# Windows: only DLLs that a new Windows 11 has, so no Visual C++ runtime (static
# CRT).
# Usage: scripts/check-linkage.sh <binary>
set -euo pipefail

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
    allowed='^(lib(c|m|dl|pthread|rt)\.so\.[0-9]+|ld-linux-x86-64\.so\.2|libgcc_s\.so\.1|libvulkan\.so\.1|libxkbcommon(-x11)?\.so\.0|libwayland-client\.so\.0|libX11(-xcb)?\.so\.[0-9]+|libxcb(-[a-z]+)?\.so\.[0-9]+|libfontconfig\.so\.1|libfreetype\.so\.6)$'
    if others="$(grep -vE "$allowed" <<< "$libraries")"; then
      echo "error: binary needs a library that is not in R-003: $(echo "$others" | tr '\n' ' ')" >&2
      exit 1
    fi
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
    # Look a new name up in the documentation of Windows before it comes in here.
    allowed='^(api-ms-win-(core|shcore)-[a-z0-9-]+|advapi32|bcryptprimitives|combase|comctl32|d3d11|dcomp|dwmapi|dwrite|dxgi|gdi32|icuuc|imm32|kernel32|ntdll|ole32|oleaut32|shell32|uiautomationcore|user32|userenv|winmm)\.dll$'
    if others="$(grep -ivE "$allowed" <<< "$dlls")"; then
      echo "error: binary imports a DLL that is not known as a part of Windows 11: $(echo "$others" | tr '\n' ' ')" >&2
      exit 1
    fi
    ;;
  *)
    echo "error: unsupported host $host" >&2
    exit 1
    ;;
esac
echo "linkage ok"
