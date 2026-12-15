# Contributing to Voxa

Bug reports and pull requests in English or Russian are welcome. Use [Issues](https://github.com/nihilmagnum/voxa/issues) for bugs and feature discussions. Follow [SECURITY.md](SECURITY.md) for private reports.

## Build and test

Install the dependencies in the [English](README.md) or [Russian](README.ru.md) setup guide. Use the current stable Rust toolchain. Run the following commands from the repository root.

```sh
rustup component add clippy rustfmt
cargo build --locked
make check
```

`make check` validates the desktop file, tests the clipboard helper with Python and PyGObject, runs rustfmt and Clippy, and tests both the default Vulkan build and the CPU-only build. The regular tests need neither a microphone nor model weights. To work on a machine without Vulkan development tools, run `cargo test --locked --no-default-features`.

For interactive testing, use `make install` to register the desktop entry with GNOME. This replaces any existing per-user Voxa executable and launcher. Quit the running app with **Ctrl+Q** before testing another build. Start `cargo run --locked -- --probe` to test inserting a fixed phrase into a disposable field without recording.

## Package and release

To reproduce the Ubuntu 26.04 amd64 package locally, install `jq` and `dpkg-dev` alongside the Vulkan build dependencies. From a Git checkout, run

```sh
cargo install cargo-deb --version 3.8.0 --locked
deb=$(bash scripts/package-deb.sh)
apt-get --simulate install "$deb"
```

To publish a release, update the version in `Cargo.toml`, refresh `Cargo.lock` with `cargo check` and commit both files. Tag the release commit with `v` followed by that version (for example, `v0.1.0`). Pushing the tag triggers [Release](.github/workflows/release.yml). It checks the version, runs `make check`, builds the package and verifies that APT can resolve its dependencies. A separate job publishes the `.deb` and `SHA256SUMS` to GitHub Releases. Pushes to `main` and pull requests only run checks.

## Test with local models

Two tests are ignored by default. They use local Ollama with `qwen3.5:9b` and a Whisper model. Provide a synthetic recording containing “привет” as mono 16 kHz little-endian float32 PCM without a container header.

```sh
export VOXA_MODEL="$HOME/.local/share/voxa/ggml-large-v3.bin"
export VOXA_AUDIO=/path/to/greeting.raw
cargo test --locked -- --include-ignored
```

For a single sample, run `cargo run --locked --release --example replay -- "$VOXA_AUDIO"`. The replay tool prints transcripts to the terminal. Use synthetic data. See the [Russian corpus guide](tests/corpus/README.md) for comparisons across recordings.

## Code map

| Path | Responsibility |
| --- | --- |
| [src/domain](src/domain) | Dictation state transitions, dictionary rules and validation of proposed edits |
| [src/application](src/application) | Recording and insertion flow, model selection, credentials and persistence interfaces |
| [src/infrastructure](src/infrastructure) | Microphone, Whisper, providers, keyring, desktop portals and insertion helpers |
| [src/presentation](src/presentation) | GTK window, recording panel and localized controls |
| [src/main.rs](src/main.rs) | Application startup and component wiring |

The [glossary](GLOSSARY.md), [specification](docs/spec.md), [architecture decisions](docs/adr) and [verification notes](docs/verification.md) are in Russian.

## Before opening a pull request

- Explain the user-visible problem and how you tested the change. Add a focused regression test for a bug.
- For UI changes, check both languages. Keep paired labels in [text.rs](src/presentation/text.rs).
- For insertion changes, test a blank field, a focus change and a password field in a disposable session. Check the original clipboard and ensure the text appears at most once.
- For provider changes, use a local test endpoint with dummy credentials. Verify the destination, request contents and failure behavior. Never include a real key, private transcript, personal dictionary or model weights in a commit.
- Run `make check`. Mention any checks you could not run, especially those requiring GNOME or a model.
