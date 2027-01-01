# Voxa

[Русский](README.ru.md) · [User guide](docs/usage.md) · [Report a bug](https://github.com/nihilmagnum/voxa/issues)

Voice typing for **GNOME on Wayland**. Place the cursor in a chat, editor or terminal. Hold a keyboard shortcut while you speak and release it to insert the text.

<p align="center">
  <img src="docs/images/voxa-en.png" width="480" alt="Voxa showing the microphone and shortcuts for both recording modes">
</p>

Choose a model for your language. Whisper Large v3 and GigaAM v4 can handle English and Russian in the same sentence. After downloading a model, you can dictate offline on a CPU or use Vulkan for GPU acceleration.

- Use the [personal dictionary](docs/usage.md#personal-dictionary) to spell “Rabbit MQ” as `RabbitMQ`.
- In [text editing](docs/usage.md#text-editing), choose Gentle for punctuation and spoken corrections, Concise to shorten sentences or Custom to write your own prompt.

## Install on Ubuntu 26.04 (amd64)

If you previously ran `make install`, [remove the local copy](docs/usage.md#uninstall-or-switch-to-the-deb) first. Otherwise GNOME may launch the old version.

Download the `.deb` and `SHA256SUMS` from the [same release](https://github.com/nihilmagnum/voxa/releases). Run this command in a directory containing just those two files.

```sh
sha256sum --check SHA256SUMS && sudo apt install ./voxa_*_amd64.deb
```

## First dictation

1. Open Voxa and approve the shortcuts in GNOME. The interface starts in Russian. Select **English** at the bottom of the window to switch.
2. Under **Models → Speech recognition**, search by model name or language, download the model and click **Select**.
3. If you don't have Ollama, turn off **Models → Post-processing → Text editing**. The dictionary and automatic insertion still work.
4. Place the cursor in a text field. Hold **Ctrl+Alt+V** while you speak. For a longer recording, press **Ctrl+Alt+B** once to start and again to finish.

If GNOME assigned different shortcuts, you'll see them in the Voxa window. To review text before pasting it, start recording with the microphone button. [Troubleshoot missing text](docs/usage.md#if-the-text-doesnt-appear)

## Privacy

Audio stays on your computer. Voxa keeps no dictation history. You can edit transcripts locally with Ollama. If you select OpenAI, Claude or a custom server, Voxa sends it the transcript and editing instructions.

When Voxa pastes through the clipboard, a clipboard manager may keep the text in its history. In terminals, Voxa never presses Enter and cannot tell when a program is asking for a password.

[Build from source](CONTRIBUTING.md#build-from-source) · [Security](SECURITY.md) · [MIT license](LICENSE) · [Third-party software](THIRD_PARTY.md)
