#!/usr/bin/env bash
# Checks the plugin ABI (docs/abi/v1.md section 14): compiles
# include/pleat_abi.h as strict C11 for the native target and for wasm32,
# does the same with the plugins that use include/pleat_plugin.h, then builds
# and runs the golden payload checker.
#
# Usage: scripts/check-abi.sh
# Needs a C compiler (CC, default cc), a C++ compiler (CXX, default c++)
# and clang for the wasm32 check (CLANG, default clang). Set PLEAT_ABI_SKIP_WASM=1 only where clang is
# missing locally; CI always runs the wasm32 check.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cc="${CC:-cc}"
cxx="${CXX:-c++}"
clang="${CLANG:-clang}"
flags=(-std=c11 -Wall -Wextra -Werror -pedantic -I "$root/include")
out="$root/target/abi"
mkdir -p "$out"

echo '#include "pleat_abi.h"' > "$out/include.c"

echo "native header: $cc"
"$cc" "${flags[@]}" -c "$out/include.c" -o "$out/include.o"

echo "C++17 header: $cxx"
printf '#include "pleat_abi.h"\nint main(void) { return 0; }\n' > "$out/include.cpp"
"$cxx" -std=c++17 -Wall -Wextra -Werror -pedantic -I "$root/include" -c "$out/include.cpp" -o "$out/include-cpp.o"

if [[ "${PLEAT_ABI_SKIP_WASM:-0}" == "1" ]]; then
  echo "wasm32 header: SKIPPED (PLEAT_ABI_SKIP_WASM=1)"
else
  echo "wasm32 header: $clang"
  "$clang" "${flags[@]}" --target=wasm32 -ffreestanding -fsyntax-only "$out/include.c"
fi

echo "plugins in C11: $cc"
for plugin in "$root/examples/c-plugin/uppercase.c" "$root/templates/c-plugin/plugin.c"; do
  "$cc" "${flags[@]}" -Wshadow -fsyntax-only "$plugin"
  if [[ "${PLEAT_ABI_SKIP_WASM:-0}" != "1" ]]; then
    "$clang" "${flags[@]}" -Wshadow --target=wasm32 -ffreestanding -fsyntax-only "$plugin"
  fi
done

echo "entry function of a plugin in C11"
"$cc" "${flags[@]}" -Wshadow -o "$out/check_plugin" "$root/tests/abi/check_plugin.c"
"$out/check_plugin"

echo "golden payloads"
"$cc" "${flags[@]}" -o "$out/check_golden" "$root/tests/abi/check_golden.c"
"$out/check_golden" "$root/docs/abi/golden"
