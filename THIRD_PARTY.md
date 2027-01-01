# Third-party software and models

The [MIT license](LICENSE) covers Voxa's own source, documentation and artwork. Dependencies, system libraries and downloaded weights retain their respective licenses.

## Building Voxa

[Cargo.lock](Cargo.lock) records the Rust dependency versions. These commands show the dependency graph and declared licenses for your build.

```sh
cargo tree --locked
cargo metadata --locked --format-version 1
```

| Component | Role | License information |
| --- | --- | --- |
| [whisper-rs and whisper-rs-sys](https://codeberg.org/tazz4843/whisper-rs) | Rust bindings and native build | Unlicense for the bindings |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | Native speech recognition, built by whisper-rs-sys | [MIT notice from the bundled source](docs/licenses/whisper.cpp.txt) |
| [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) | GGUF speech recognition and Rust bindings in `voxa-gigaam` | MIT, see also the [third-party notices](https://github.com/handy-computer/transcribe.cpp/blob/main/THIRD-PARTY-LICENSES.md) |
| [gtk4-rs](https://github.com/gtk-rs/gtk4-rs) | GTK bindings | MIT |
| [ashpd](https://github.com/bilelmoussaoui/ashpd) | Desktop portals | MIT |
| [ksni](https://github.com/iovxw/ksni) | Status icon and menu in the GNOME top bar | Unlicense |
| [x11rb](https://github.com/psychon/x11rb) | Floating recording controls | MIT or Apache-2.0 |
| [ureq](https://github.com/algesten/ureq) | HTTP requests | MIT or Apache-2.0 |

This table highlights major components. For a binary distribution, review all dependencies for the chosen features and target, including native code. Include the required license texts and notices with the binaries. The project uses system-provided GTK, audio tools, IBus and GNOME services.

## Models and services

Voxa's source tree contains no model weights. Check the license for each model before using or redistributing it.

- Whisper downloads use the [Whisper files on Hugging Face](https://huggingface.co/ggerganov/whisper.cpp). See the [Whisper project](https://github.com/openai/whisper) for model details.
- Voxa discovers compatible GGUF speech models through the [Hugging Face API](https://huggingface.co/models?pipeline_tag=automatic-speech-recognition&library=transcribe.cpp&sort=downloads). Each publisher provides the model files, language list, available FLEURS scores and license terms in its repository.
- Optional voice activity detection uses [Silero VAD](https://github.com/snakers4/silero-vad). Voxa downloads the [whisper.cpp weights](https://huggingface.co/ggml-org/whisper-vad/tree/main) only on request.
- Local editing uses [Ollama](https://ollama.com/) to manage models. The downloadable catalog comes from the [community Ollama Library API](https://ollama.kinduff.com/). Check the model's own entry in the [Ollama library](https://ollama.com/library).
- OpenAI, Claude and custom API connections use services configured by the user. Each service has its own terms, pricing and data handling policy.
