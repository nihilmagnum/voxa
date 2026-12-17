# Contributing to Voxa

Bug reports and pull requests in English or Russian are welcome. Use [Issues](https://github.com/nihilmagnum/voxa/issues) for bugs and feature discussions. Follow [SECURITY.md](SECURITY.md) for private reports.

## Build from source

Voxa targets GNOME on Wayland. Install [Rust and Cargo](https://rustup.rs/) 1.93 or later. Use the current stable toolchain for development. The microphone needs PulseAudio or PipeWire's PulseAudio service. The floating panel uses XWayland.

On Ubuntu 26.04, install the dependencies and clone the repository.

```sh
sudo apt install git build-essential cmake clang libclang-dev pkg-config \
  libgtk-4-dev libvulkan-dev glslc spirv-headers desktop-file-utils pulseaudio-utils \
  ibus python3-gi gir1.2-ibus-1.0 libsecret-tools xwayland
git clone https://github.com/nihilmagnum/voxa.git
cd voxa
```

Quit any running copy with **Ctrl+Q**. Run the following commands as your normal user. The desktop entry lets GNOME associate global shortcuts with Voxa.

```sh
make install
"$HOME/.local/bin/voxa"
```

For a CPU-only build, omit `libvulkan-dev`, `glslc` and `spirv-headers` and use `make install CARGO_FLAGS=--no-default-features`.

The per-user launcher takes precedence over the system package. Run `make uninstall` from the checkout to remove both local binaries, launcher, icon and login entry. Your models, settings and keys stay in place.

## Run the checks

Run the checks from the repository root.

```sh
rustup component add clippy rustfmt
make check
```

`make check` validates the desktop file, tests the clipboard helper with Python and PyGObject, runs rustfmt and Clippy, and tests both the default Vulkan build and the CPU-only build. The regular tests need neither a microphone nor model weights. To work on a machine without Vulkan development tools, run `cargo test --locked --no-default-features`.

To test insertion without recording, quit Voxa and run `cargo run --locked -- --probe`. Use a shortcut in a blank document to insert the test phrase.

## Package and release

To build the Ubuntu 26.04 amd64 package locally, install `jq` and `dpkg-dev` alongside the Vulkan build dependencies. Run these commands from a Git checkout.

```sh
cargo install cargo-deb --version 3.8.0 --locked
deb=$(bash scripts/package-deb.sh)
apt-get --simulate install "$deb"
```

To publish a release, update the version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check` and commit both files. Tag the release commit with `v` followed by that version (for example, `v0.1.0`). Pushing the tag triggers [Release](.github/workflows/release.yml). It checks the version, runs `make check`, builds the package and verifies that APT can resolve its dependencies. A separate job publishes the `.deb` and `SHA256SUMS` to GitHub Releases. Pushes to `main` and pull requests only run checks.

## Test with local models

Three tests are ignored by default. They use local Ollama with `qwen3.5:9b`, a Whisper model and GigaAM v4 installed through Voxa. Provide a synthetic recording containing “привет” as mono 16 kHz little-endian float32 PCM without a container header.

```sh
export VOXA_MODEL="$HOME/.local/share/voxa/ggml-large-v3.bin"
export VOXA_AUDIO=/path/to/greeting.raw
cargo test --locked -- --include-ignored
```

To replay with GigaAM, select it in Voxa, unset `VOXA_MODEL` and run `make build` to build the sibling `voxa-gigaam` worker. Replay uses the saved recognition settings and local default editor. For a single sample, run `cargo run --locked --release --example replay -- "$VOXA_AUDIO"`. The replay tool prints transcripts to the terminal. Use synthetic data. See the [Russian corpus guide](tests/corpus/README.md) for comparisons across recordings.

## Code map

| Path | Responsibility |
| --- | --- |
| [src/domain](src/domain) | Dictation state transitions, dictionary rules and validation of proposed edits |
| [src/application](src/application) | Recording and insertion flow, model selection, credentials and persistence interfaces |
| [src/infrastructure](src/infrastructure) | Microphone, Whisper, GigaAM, providers, keyring, desktop portals and insertion helpers |
| [src/presentation](src/presentation) | GTK window, recording panel and localized controls |
| [src/main.rs](src/main.rs) | Application startup and component wiring |

The [glossary](GLOSSARY.md), [specification](docs/spec.md), [architecture decisions](docs/adr) and [verification notes](docs/verification.md) are in Russian.

## Before opening a pull request

- Explain the user-visible problem and how you tested the change. Add a focused regression test for a bug.
- For UI changes, check both languages. Keep paired labels in [text.rs](src/presentation/text.rs).
- For insertion changes, test a blank field, a focus change and a password field in a disposable session. Check the original clipboard and ensure the text appears at most once.
- For provider changes, use a local test endpoint with dummy credentials. Verify the destination, request contents and failure behavior. Never include a real key, private transcript, personal dictionary or model weights in a commit.
- Run `make check`. Mention any checks you could not run, especially those requiring GNOME or a model.
