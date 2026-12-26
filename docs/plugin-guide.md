# Write a plugin

A Pleat plugin is one file, in one of two kinds:

- **WASM**: runs in a sandbox, and the same file works on Linux and Windows.
  Take this one unless you need the system.
- **Native**: a library for one system. It is not sandboxed, so its user has to
  trust it as native code.

You can write either kind in Rust, with the SDK, or in C11, with two headers.
Other languages work too if they follow the binary contract,
[abi/v1.md](abi/v1.md).

The plugin API is 0.1 and can still change. A plugin for 0.1 runs only in a
Pleat with 0.1: [plugin-compatibility.md](plugin-compatibility.md).

## Get the tools

These commands are for Ubuntu 22.04 or later. On another Linux, install the
packages of the same purpose. Rust needs `gcc` as its linker. C needs `clang`
and `lld` for WASM, and `gcc` or `clang` for a native library.

```sh
sudo apt-get update
sudo apt-get install -y ca-certificates curl git gcc libc6-dev clang lld
```

For a plugin in Rust, and to build Pleat itself:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
rustup target add wasm32-unknown-unknown
```

The templates, the samples and the headers are in Pleat's repository. Run this
and every later block from the folder in which you want to have your plugin:

```sh
git clone --depth 1 https://github.com/daniel-kindl/pleat
```

## Rust

Copy the template, whose command inserts a text at the caret:

```sh
cp -r pleat/templates/rust-plugin hello-rust
```

Build the WASM module, `target/wasm32-unknown-unknown/release/hello.wasm`:

```sh
cd hello-rust
cargo build --release --target wasm32-unknown-unknown
```

Or build the native library, `target/release/libhello.so`, or
`target\release\hello.dll` on Windows:

```sh
cd hello-rust
cargo build --release
```

The manifests are `wasm.json` and `native.json`. They differ only in `kind`.

The SDK is not on crates.io yet, so the template takes it from Pleat's
repository. `Cargo.lock` keeps the version that you built with, and
`cargo update` takes the newest one. To read its documentation, run
`cargo doc --open`.

## C11

Copy the template, which does the same, and the two headers:

```sh
cp -r pleat/templates/c-plugin hello-c
cp pleat/include/pleat_abi.h pleat/include/pleat_plugin.h hello-c/
```

Build the WASM module:

```sh
cd hello-c
clang --target=wasm32 -mcpu=mvp -mbulk-memory -std=c11 -O2 \
  -ffreestanding -nostdlib -Wl,--no-entry -o hello.wasm plugin.c
```

There is no C library in it: a module that imports anything but the functions of
Pleat does not load. `-mbulk-memory` lets clang copy memory without `memcpy`.

Or build the native library on Linux:

```sh
cd hello-c
gcc -std=c11 -O2 -shared -fPIC -fvisibility=hidden -o hello.so plugin.c
```

On Windows, in a developer prompt of Visual Studio:

```bat
cl /std:c11 /O2 /MT /LD plugin.c /Fehello.dll
```

`pleat_plugin.h` gives the functions of Pleat one name for both kinds, and its
macro `PLEAT_PLUGIN` exports the plugin and embeds the manifest, which is JSON
at the end of `plugin.c`.

## Make it yours

1. Replace the identifier `example.hello` with your own, such as
   `yourname.plugin`, in the manifest and in the code. The identifier of a
   command starts with the one of its plugin.
2. Declare in `capabilities` what the plugin uses, and nothing more. The user
   has to grant each one. The names are in [abi/v1.md](abi/v1.md), section 13.
3. Register commands and the other contributions in `activate`. The fields of
   the manifest and of each registration are in sections 11.2 and 11.3.

## Samples

Two samples turn the letters of the selection into upper case, and read a long
selection in several parts: `examples/rust-plugin` and `examples/c-plugin`.

```sh
cd pleat/examples/rust-plugin
cargo build --release --target wasm32-unknown-unknown
cargo build --release
```

```sh
cd pleat/examples/c-plugin
clang --target=wasm32 -mcpu=mvp -mbulk-memory -std=c11 -O2 -I ../../include \
  -ffreestanding -nostdlib -Wl,--no-entry -o uppercase.wasm uppercase.c
gcc -std=c11 -O2 -shared -fPIC -fvisibility=hidden -I ../../include \
  -o uppercase.so uppercase.c
```

## Run it

Pleat is in development and does not read a `plugins` folder yet. Until it does,
it loads one plugin that you name, and F5 runs one command, whose identifier has
to be `example.upper.run`. The samples have it. To try your own plugin, use this
identifier for its command, and `example.upper` for the plugin.

1. Build Pleat. This needs Rust, also for a plugin in C, and on Linux a C++
   compiler and the headers of the libraries that Pleat uses. On Ubuntu:

   ```text
   sudo apt-get install -y build-essential pkg-config libvulkan-dev \
     libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev \
     libx11-xcb-dev libfontconfig-dev libfreetype-dev
   cd pleat
   cargo build --workspace --release --locked
   ```

   On Windows, only the `cargo` command.
2. Copy the plugin next to the program, `target/release/pleat`.
3. In the folder `pleat`, start Pleat with the plugin's file name, its SHA-256 and what you grant:

   ```text
   PLEAT_PLUGIN_FILE=uppercase.wasm \
   PLEAT_PLUGIN_DIGEST=$(sha256sum <target/release/uppercase.wasm | cut -d ' ' -f 1) \
   PLEAT_PLUGIN_GRANTS=document.read,document.edit,commands.register \
   target/release/pleat notes.txt
   ```

   For a native library, also set `PLEAT_PLUGIN_NATIVE_TRUSTED=on`.
4. Select a text and press F5.

If the plugin does not load, the status line says why. After three failures in
ten minutes, Pleat disables a plugin. To use it again, close Pleat and remove it
from `data/quarantine.toml` next to the program.
