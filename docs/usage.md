# Voxa user guide

[Installation and first dictation](../README.md) · [Русский](usage.ru.md)

## Dictate into another app

Place the cursor in a text field and start recording with a shortcut. Keep that field focused until the text appears. If you switch fields or apps, you can copy the result from Voxa.

| Recording mode | Suggested shortcut |
| --- | --- |
| Hold while speaking | **Ctrl+Alt+V** |
| Press once to start and again to finish | **Ctrl+Alt+B** |

GNOME assigns the shortcuts. If you dismissed the first prompt, click **Set up keyboard shortcuts**. To change a binding, click **Change keyboard shortcuts**, open **Global Shortcuts** in GNOME and click the pencil next to the action.

On the floating panel, **✓** finishes the recording and **×** discards it. The panel requires XWayland. If the shortcuts stop responding during a recording, finish it in the Voxa window and copy the text.

**To review text before inserting it**, start recording with the microphone button in Voxa. The result stays in the window. To copy an excerpt, select it and press **Ctrl+C**.

### If the text doesn't appear

When you need to paste manually, the panel offers **Copy text** for five seconds. The result stays in the Voxa window until you start a new recording or quit. To delete it sooner, click the trash icon next to **Copy**. This leaves your clipboard unchanged.

| What you see | What to do |
| --- | --- |
| **Passed to app** or **Paste not confirmed** | Check the field before pasting again. The app may take a moment to show the text or may reject it. |
| **Check the end of the sentence** | Voxa transcribed the ending separately. Check the last few words and paste manually. |
| The text stays in Voxa | Check where the cursor was. Voxa skips password and numeric fields, fields of unknown type and fields where it can't confirm the text will fit. |
| No text in Chrome | Check that IBus is running. On Ubuntu it needs `ibus`, `python3-gi` and `gir1.2-ibus-1.0`. |

To test insertion without a microphone or models, quit Voxa with **Ctrl+Q**, run `voxa --probe` and use a shortcut in a blank document. Voxa inserts the test phrase “Проверка Voxa”.

### Clipboard and terminals

In some apps, Voxa temporarily puts the transcript on the clipboard. Once the app responds, Voxa restores the previous text unless you've copied something else. If the app hangs, the transcript may stay on the clipboard until the app responds or you copy something new. **Clipboard managers may keep the transcript in their history.**

This method requires an empty clipboard or up to 1 MiB of plain text. If the clipboard contains an image, a file or formatted text, Voxa leaves it untouched and offers manual copying.

In a terminal, Voxa inserts one line without pressing Enter. It can't tell when the program inside the terminal is asking for a password. Avoid dictating passwords.

## Personal dictionary

If the model spells a name several ways, add a single entry in **Personal dictionary**.

| Field | Example |
| --- | --- |
| How to write it | `RabbitMQ` |
| How it sounds | `Rabbit MQ` |
| Add pronunciation | `рэббит эм кью` |

If you enter only a spelling, Voxa corrects capitalization. For example, `NoSQL` corrects `nosql` but leaves the separate words “no SQL” alone.

Changes apply to your next dictation, even with editing off. For recordings up to 30 seconds, Voxa also gives Whisper your preferred spellings as hints.

## Speech recognition

Open **Models → Speech recognition**. If the model you want isn't installed, click **Download**. Once it's installed, click **Select** unless the model already shows **✓ Selected**.

Whisper Large v3 is the default. The selected model and other installed models appear first, followed by up to 30 compatible GGUF models ranked by monthly downloads on Hugging Face, then Whisper variants. Opening the tab refreshes each catalog if 24 hours have passed since its last successful update. Installed models remain available offline, even if they leave the ranking.

Search covers the full saved catalog of compatible models, including those outside the top 30. Enter a model name, Hugging Face repository, language or language code, such as `de`. Clear the search field to return to the default list.

Click the codes under a model name to see its languages and FLEURS scores. WER measures word errors and CER measures character errors. Compare the same metric for the same language. Lower is better. A dash means the publisher provided no score.

Each row shows the publisher or the whisper.cpp engine below the model name. You can install models with the same filename from different publishers. For whisper.cpp variants, Voxa lists the model and benchmark sources separately. The scores are for GGUF Q8_0 on transcribe.cpp. Results may differ for the downloadable GGUF F16 files and whisper.cpp models.

Your choice applies to the next dictation. Voxa stores files in `~/.local/share/voxa/`. New GGUF downloads and their metadata go under `gguf/<publisher>/<repository>/` in that directory.

The settings above the model list apply to your next dictation.

- Whisper uses **Fast** by default. **Beam Search** compares several transcriptions and can take longer. Selecting a GGUF model hides this setting and preserves your choice for Whisper.
- **Voice activity detection (VAD)** skips silence at the start and end of the recording and keeps pauses between words. It's off by default. Click **Download and enable** to install Silero VAD. You can then switch it on and off without downloading it again.

Voxa loads the model as you speak. After five minutes of inactivity, Voxa unloads Whisper from GPU memory. The first dictation after startup or such a pause may take a little longer. If Vulkan acceleration fails, Voxa retries transcription on the CPU.

Quit Voxa with **Ctrl+Q** before using the following commands. For a source installation, use `"$HOME/.local/bin/voxa"` in place of `voxa` if that directory isn't in your `PATH`.

- **Use an existing Whisper model.** Run `VOXA_MODEL="$HOME/.local/share/voxa/ggml-large-v3.bin" voxa` with the path to your file. This hides the model picker until you quit.
- **CPU only.** Start Voxa with `VOXA_CPU=1 voxa`. Voxa also asks local Ollama to use the CPU for editing.

## Text editing

Under **Models → Post-processing**, turn on **Text editing** and choose a mode. Voxa saves your choice and applies it to the next dictation with any service. The window header shows the active service.

- **Gentle** (default) keeps your wording, adds punctuation and handles spoken corrections. “Move the meeting to Tuesday, sorry, Thursday” → “Move the meeting to Thursday.”
- **Concise** removes filler and lets the model rephrase what you said. “So, um, I just wanted to ask if you could please check the build” → “Could you please check the build?” Review the result before sending if exact wording matters.
- **Custom** replaces the built-in instructions with your own prompt. The first time you open the editor, Voxa suggests a prompt in the interface language. Edit or replace it and click **Save**. Voxa sends the transcript as a separate message and accepts any nonempty reply without checking it. Voxa keeps your prompt when you switch modes. Click **Edit** to change it.

**Check edits** applies to **Gentle** and **Concise** and is on by default. Voxa compares the edit with the transcript and rejects unexpected changes. Turn it off to accept edits even if the model changes the meaning, a name or a number. Automatic insertion still works.

Set **Editing timeout (s)** to the number of seconds Voxa should wait after speech recognition finishes. The default is 180 seconds for local Ollama and 90 seconds for other services. Your setting applies to all modes and services starting with the next dictation.

If editing times out, the model is unavailable or the response is empty, Voxa uses the original transcript with dictionary substitutions. The same applies if Voxa rejects the edit. Automatic insertion still works. The Voxa window shows the reason. Voxa won't send your text to another service if editing fails.

### On this computer

Editing is on by default with `qwen3.5:9b`. Start [Ollama](https://ollama.com/) at `127.0.0.1:11434` and open the **Ollama** tab. You can browse the catalog while Ollama is offline.

If the model isn't installed, click **Download**. To switch models, click **Select**. If you were using a cloud service, it stays active until you confirm your choice.

Opening the **Ollama** tab refreshes the [model list](https://ollama.kinduff.com/) if it is more than a day old. Each group lists recently updated model families first.

### OpenAI or Claude

1. On the provider's tab, enter your API key and click **Connect**. The key needs permission to list and use the models you want.
2. Click **Select** next to a model. Only then will Voxa send the service your transcript and editing instructions. API charges may apply.

Audio and the dictionary file stay on your computer. The transcript may contain dictionary terms. Voxa stores the key in the GNOME keyring. Replace or delete it on the provider's tab. Removing the active key switches off editing.

### Custom API

For a server that supports OpenAI Chat Completions, open the **Custom API** tab.

1. Enter the full base URL, including any path prefix. Examples include `http://127.0.0.1:11434/v1` for local Ollama and `https://example.org/api/v1` for a remote server. Use HTTPS for remote servers. Plain HTTP exposes the text and key to the network.
2. If the server requires a key, enter it in the key field.
3. Click **Load models**, then **Select** next to the model you want. If the server doesn't support `GET /models`, enter the exact model ID and click **Select** or press **Enter**. Voxa checks the model's availability on your first dictation.

Voxa appends `/models` or `/chat/completions` to the base URL. The saved key is tied to the full address, including the port and path. Enter it again after changing the address. Voxa remembers one custom connection.

Use the trash icon to forget the connection. If the keyring is locked, unlock it and click **Retry removing the custom API key** under **Post-processing**. This works even with editing off.

## Run in the background

Closing the main window cancels an active recording. Shortcuts stay available. To reopen the window, search for Voxa in GNOME or use its icon in the top bar. The icon requires AppIndicator support.

Enable **☰ → Start at login** to start Voxa without a window. To quit completely, press **Ctrl+Q** in the Voxa window.

## Settings and recovery

| Default path | Contents |
| --- | --- |
| `~/.config/voxa/language` | Interface language. Change it at the bottom of the main window independently of the language you speak. |
| `~/.config/voxa/models.json` | Model selection, recognition and editing settings, custom prompt and server address. The keyring stores API keys separately. |
| `~/.config/voxa/dictionary.json` | Personal dictionary. If the file is absent, Voxa reads the old `dictionary.txt`. |
| `~/.cache/voxa/` | Model catalogs |

If Voxa can't read the dictionary, it disables saving. If it can't read `models.json`, it disables editing and automatic insertion. With Large v3 installed or `VOXA_MODEL` set, you can still dictate and copy manually. Restore the affected file and restart Voxa.

## Uninstall or switch to the .deb

Your settings, models and saved keys stay on your computer. If you no longer need the keys, remove them in Voxa before quitting.

- **Switch from source to the package.** Quit with **Ctrl+Q**, run `make uninstall` from the checkout, then [install the package](../README.md#install-on-ubuntu-2604-amd64). Re-enable **Start at login** if needed.
- **Remove the package.** Disable **Start at login**, quit Voxa and run `sudo apt remove voxa`.
