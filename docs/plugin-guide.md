# Write a plugin

A Pleat plugin is one file, in one of two kinds:

- **WASM**: runs in a sandbox, and the same file works on Linux and Windows.
  Take this one unless you need the system.
- **Native**: a library for one system. It is not sandboxed, so its user has to
  trust it as native code.

You can write either kind in Rust, with the SDK, or in C11, with two headers.
Other languages work too if they follow the binary contract,
[abi/v1.md](abi/v1.md).

The plugin API is 0.4 and can still change. A plugin for 0.4 runs only in a
Pleat with 0.4: [plugin-compatibility.md](plugin-compatibility.md).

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
4. A command can propose a shortcut, with `shortcut` or in Rust
   `Host::register_command_with_shortcut`. The shortcuts of the user and of Pleat
   win over it.
5. If the plugin needs settings, read them with `settings_get` (section 11.4),
   in Rust with `Host::setting`, each time it uses them. They come from the file
   `config/plugins/<identifier>.toml`, which the user writes. Tell the user which
   keys there are: Pleat does not know them.

6. A WASM plugin forgets what it has when Pleat closes, and when Pleat stops it in
   a call. Keep what has to stay with `storage_set` (section 11.11), in Rust
   `Host::store` and `Host::stored`. It needs the capability `storage.private`.
   Write a value when it changes, not in `deactivate`, which may not run.
7. Do what takes long in a background job: `job_spawn` (section 11.7), in Rust
   `Host::spawn_job` and `Plugin::job`. It needs the capability `jobs.spawn`.
   Pleat cancels a job when the user runs a command of the same plugin, so ask
   `is_cancelled` every few milliseconds and stop. A WASM plugin that does not
   stop within 100 ms starts anew. The edits of a job count only if the text has
   not changed since the job began. A job cannot use services yet.
8. Each call of a WASM plugin has a limit of fuel. Entering a function or a turn of
   a loop takes the fuel for all of its instructions, also for the branches of a
   `match` that do not run. Where a call goes through much text, keep the loops
   small and move rare branches into functions with `#[inline(never)]`. The command
   that shows the metrics of the plugins says how much a call took.

## Samples

Two samples turn the letters of the selection into upper case, and read a long
selection in several parts: `examples/rust-plugin` and `examples/c-plugin`. The
one in Rust turns them into lower case with the setting `lower = true`.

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
2. Copy the plugin into the folder `plugins` next to the program, such as
   `target/release/plugins`. Make the folder if it is not there.
3. Name the plugin in the file `pleat.toml` next to the program, with the SHA-256
   of its file and what you grant. `sha256sum` prints it, or
   `Get-FileHash` in PowerShell:

   ```toml
   [plugins."example.upper"] # the identifier of the plugin
   digest = "<the SHA-256>"
   grants = ["document.read", "document.edit", "commands.register"]
   ```

   A native library also needs `native_trusted = true`: its code can do all that
   Pleat can. [configuration.md](configuration.md) has the other keys.
4. Start Pleat with a file, select a text and press Ctrl+Shift+P. The palette
   lists the commands of your plugin. Type a part of the title, and press Enter.
   A text transform is there once the plugin runs.

If the plugin does not load, the status line says why. After you build it again,
it has another SHA-256. After three failures in
ten minutes, Pleat disables a plugin. A banner says so: to use the plugin again,
press Enable there, or run "Enable" with its name from the palette.
