# Voxa

[Русский](README.ru.md) · [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) · [MIT license](LICENSE)

Dictate into a text field on **GNOME Wayland**. Voxa transcribes speech on your computer with Whisper. Hold a shortcut to record, release it to insert the text, or use the microphone button to review and copy the result.

<p align="center">
  <img src="docs/images/voxa-en.png" width="480" alt="Voxa ready to record, with shortcut controls, model selection, personal dictionary and interface language">
</p>

- Speak English, Russian, or a mix of both. Choose the interface language independently.
- Teach Voxa how to spell names and technical terms with a personal dictionary.
- Optionally clean up punctuation, hesitations and spoken corrections. Use local Ollama, OpenAI, Claude or a custom OpenAI-compatible server.
- Work offline after downloading the local models. A CPU is enough. Vulkan acceleration is enabled in the default build.

## Install on Ubuntu 26.04 (amd64)

Download the `.deb` and `SHA256SUMS` from the same [GitHub release](https://github.com/nihilmagnum/voxa/releases). In a directory containing just these two files, run

```sh
sha256sum --check SHA256SUMS && sudo apt install ./voxa_*_amd64.deb
```

If you previously ran `make install`, quit Voxa with **Ctrl+Q** and run `make uninstall` from the checkout first. Otherwise GNOME may start the old copy. Re-enable **Start at login** if needed.

## Install from source

Voxa targets Linux with GNOME on Wayland. You need [Rust and Cargo](https://rustup.rs/) 1.93 or later, GTK 4 and a microphone accessible through PulseAudio or PipeWire's PulseAudio service. The floating recording controls use XWayland.

On Ubuntu 26.04, run these commands to install the dependencies and build Voxa.

```sh
sudo apt install git build-essential cmake clang libclang-dev pkg-config \
  libgtk-4-dev libvulkan-dev glslc desktop-file-utils pulseaudio-utils \
  ibus python3-gi gir1.2-ibus-1.0 libsecret-tools
git clone https://github.com/nihilmagnum/voxa.git
cd voxa
make install
"$HOME/.local/bin/voxa"
```

Run `make install` as your normal user. It builds a release binary and installs the launcher and icon that GNOME uses for shortcut settings. To build without Vulkan, omit `libvulkan-dev` and `glslc` and run `make install CARGO_FLAGS=--no-default-features`.

## Your first dictation

1. **Switch to English** with the **English** button at the bottom of the main window. The initial language is Russian.
2. Open **Models → Speech recognition**. Download a multilingual Whisper model and select it. Large v3 is the default selection. Model weights are downloaded separately.
3. For a first run with Whisper alone, turn off **Models → Post-processing → Gentle editing**. The personal dictionary still works.
4. Click the microphone, say a short sentence, then click **Stop recording**. Select part of the result and press **Ctrl+C**, or click **Copy** for the whole text.

To dictate directly into another app, approve the shortcuts in GNOME, place the cursor in a blank text field and leave the focus there until insertion completes.

| Control | Action |
| --- | --- |
| Hold **Ctrl+Alt+V** | Record while held and finish on release |
| Press **Ctrl+Alt+B** | Press once to start and again when you finish speaking |
| **×** or **✓** on the floating panel | Discard the recording or finish it |

These are suggested bindings. Check the actual shortcuts in the window or use **Change keyboard shortcuts**. If the field changes or Voxa cannot confirm it, copy the result manually.

Closing the window cancels an active recording and keeps shortcuts available. Use the **☰** menu to enable **Start at login** or quit Voxa completely (**Ctrl+Q**).

## Models and editing

Open **Models → Post-processing** and enable **Gentle editing** to select an editor. The header shows where editing takes place. A selection made after recording starts cannot redirect that recording.

| Editor | Setup |
| --- | --- |
| Ollama (default) | Start [Ollama](https://ollama.com/) on `127.0.0.1:11434`. Download and select a local text model. The default is `qwen3.5:9b`. |
| OpenAI or Claude | Connect with a provider API key and select a model. API charges may apply. |
| Custom API | Enter a base URL such as `http://127.0.0.1:11434/v1` and an optional Bearer key. Load models or enter an ID manually. The server must support `POST /chat/completions`. |

Voxa refreshes the [Whisper](https://huggingface.co/ggerganov/whisper.cpp/tree/main) and [Ollama](https://ollama.kinduff.com/) catalogs when you open their tabs if the cached lists are older than a day. Downloads and model changes require your action. Model weights have their own licenses.

For a spoken correction such as “Meet on Monday, sorry, Friday”, the editor can return “Meet on Friday.” Voxa checks the proposed edit against the transcript. If editing fails or the check rejects the edit, Voxa uses the transcript with dictionary substitutions. Check the result before sending it, especially for mixed-language phrases and numbers.

## Privacy and insertion

- **Audio stays local.** Voxa keeps recordings in memory during processing and the latest result until the next recording begins or the app exits.
- **Remote editing is optional.** A selected remote editor receives the transcript and editing instructions. The transcript may contain dictionary terms. Keys are stored in the GNOME keyring. Use HTTPS for remote servers. Loopback requests bypass system proxies.
- **Insertion depends on the target app.** Voxa uses AT-SPI, then IBus when available. Some apps need a temporary clipboard paste. Voxa restores the previous plain text after the app responds if the clipboard is still under its control. Clipboard managers may retain the transcript.
- **Terminals receive one line without Enter.** Voxa cannot tell when a program inside a terminal is asking for a password. Avoid dictating sensitive information there.

See the [user guide](docs/usage.md) for dictionary examples, server configuration, storage paths, limitations and troubleshooting.

## Development

Run `make check` for formatting, Clippy, desktop entry validation and tests with and without Vulkan. The [contributing guide](CONTRIBUTING.md) covers model tests and desktop checks. Report bugs in [Issues](https://github.com/nihilmagnum/voxa/issues). Follow the [security policy](SECURITY.md) for sensitive reports.

To uninstall, disable **Start at login** and quit Voxa. Run `sudo apt remove voxa` for the package or `make uninstall` from the checkout for a source installation. Both leave your models, settings and keys in place. Remove saved keys from the app first if you no longer need them.

## License

Voxa is distributed under the [MIT License](LICENSE). See [third-party software and models](THIRD_PARTY.md) for the components used by Voxa.
