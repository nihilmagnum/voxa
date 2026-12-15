# Voxa user guide

[Installation and first recording](../README.md) · [Русский](usage.ru.md)

## Run in the background

Enable **☰ → Start at login** to use your shortcuts as soon as you sign in to GNOME. This is off by default. The switch manages `~/.config/autostart/io.github.nihilmagnum.Voxa.desktop`. The command `voxa --background` starts Voxa without a window. The microphone and Whisper stay idle until you start dictating.

Closing the main window cancels an active recording and hides the window. Shortcuts stay active. Click the Voxa icon in the GNOME top bar and choose **Open Voxa** or **Quit Voxa**. The icon requires AppIndicator support. If the icon is missing, open Voxa from the app launcher.

In the main window, choose **☰ → Quit Voxa** or press **Ctrl+Q** to exit completely. Quit before restarting with different environment variables.

## Choose a model

Open **Models**. Each local catalog shows the selected model first, then installed models, then available downloads. Within a group, recently updated families come first. The dates come from the base file on Hugging Face or the Ollama family listing. An update date may differ from the original release date.

| Component | Where the data comes from | What to expect |
| --- | --- | --- |
| Speech recognition | [Whisper models for whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp/tree/main) | Multilingual models. Voxa verifies the download size and SHA-256. |
| Local editing | [Community Ollama catalog](https://ollama.kinduff.com/) and the local Ollama service | Approximate download sizes. Ollama downloads and stores the weights. |
| Remote editing | The selected provider's models API | Availability depends on your account and the permissions of your key. |

Local catalogs are cached for 24 hours. If a refresh fails, Voxa uses the last available list and checks installed models locally. Catalog requests omit dictation audio, transcripts and dictionary entries.

To use a Whisper model you already have, set `VOXA_MODEL` to its absolute path for one launch. This overrides the saved selection and hides the Whisper picker for that process.

```sh
VOXA_MODEL="$HOME/.local/share/voxa/ggml-large-v3.bin" "$HOME/.local/bin/voxa"
```

With a Vulkan build, a failed GPU worker triggers a CPU transcription attempt. To start on CPU and also request CPU editing from the local Ollama service, set `VOXA_CPU=1`. Leave the variable unset to restore normal device selection.

## Configure editing

### On this computer

Use **Models → Post-processing → Ollama**. You can browse and search the catalog while Ollama is offline. To download or select a model, start the local service at `127.0.0.1:11434` and reopen the tab. The default editor is `qwen3.5:9b`. When **Gentle editing** is off, Voxa applies dictionary substitutions without calling an editing model.

### OpenAI or Claude

1. Enable **Gentle editing** and open the provider's tab.
2. Enter a key with permission to list and use the models you want. Click **Connect**. Voxa requests the model list to check the key before storing it.
3. Select a model. Opening the tab alone leaves the current editor selected.

OpenAI requests use the Responses API with `store: false`. Claude requests use the Messages API. Review your provider's data policy and billing terms before dictating. Replace or delete a key on the provider's tab. Removing an active key switches off editing.

Starting dictation while Voxa checks a replacement key cancels the change and keeps the previous key. If the keyring is already saving the new key for the active provider, Voxa skips cloud editing for that recording and applies your dictionary locally.

### Custom API

Enter the full base URL, including any path prefix, such as `https://example.org/api/v1`. Use HTTPS for remote endpoints. Plain HTTP exposes the text and any Bearer key to the network. Requests to localhost and loopback IPs bypass the proxy. Voxa does not follow redirects.

- **Load models** sends `GET /models` under the base URL. A saved connection refreshes its list when you open the tab.
- If the server has no list endpoint, enter the exact model ID and click **Select**. The first editing request tests the ID.
- Editing sends `POST /chat/completions` with system and user messages and `stream: false`. An incomplete response falls back to the original transcript with dictionary substitutions.

Voxa remembers one custom connection. The optional key is bound to the full base URL, including port and path. Enter the key again after changing the address. Starting a recording or changing model settings while the key is being saved cancels the pending selection.

Use the trash icon to forget the connection. If the keyring is unavailable, unlock it and use **Retry removing the custom API key** on the post-processing page. You can do this with editing switched off.

## Personal dictionary

In **Personal dictionary**, enter `RabbitMQ` under **How to write it**. Type `Rabbit MQ` under **How it sounds**, then use **Add pronunciation** for another variant such as `рэббит эм кью`. Click **Add**. Each entry can be edited or removed individually.

Without variants, Voxa corrects capitalization. For example, `NoSQL` leaves the separate words “no SQL” alone. Preferred spellings also serve as Whisper hints for recordings up to 30 seconds. Dictionary substitutions apply to every recording.

## Shortcuts and insertion

Use **Change keyboard shortcuts** to open Voxa's GNOME settings, then edit **Global Shortcuts**. If the first permission dialog was dismissed, click **Set up keyboard shortcuts**. You can always record with the mouse and copy the result.

The floating panel shows microphone activity and processing progress. Finishing a recording captures another 200 ms to include the last syllable. Cancelling discards the recording immediately. To preserve the target field, finish a keyboard recording with its shortcut or the panel's check mark.

Voxa starts loading Whisper as you speak. If you cancel, the model may finish loading, but Voxa discards the recording without transcribing it. The model stays in memory until you use another model or quit.

If Whisper is still loading when you finish, the panel shows **Loading model** first. With editing enabled, transcription takes the first 70% of the bar and editing takes the remaining 30%. With editing off, transcription uses the entire bar. The bar moves smoothly up to the latest percentage reported by Whisper. For short recordings, Whisper may report only the start and end. Voxa estimates editing time from the text length and recent requests to the current model.

When the bar fills, the panel shows **Inserted**, **Passed to app**, or **Paste not confirmed**. If the paste is unconfirmed, check the field before pasting again. For manual insertion, click **Copy text** on the panel within five seconds. You can still copy the text from the Voxa window afterward. A second line flags editing issues or a sentence ending that needs review.

To try insertion without a microphone or models, quit Voxa with **Ctrl+Q**, run the following command and use a shortcut in a blank document. The test phrase is “Проверка Voxa”.

```sh
"$HOME/.local/bin/voxa" --probe
```

| Symptom | What to check |
| --- | --- |
| Text stays in Voxa | Keep the same input focused throughout dictation. Passwords, numeric fields and fields whose type cannot be verified may require manual copying. |
| Chrome gets no text | Check that IBus is running. Voxa temporarily selects its input method when direct AT-SPI insertion is unavailable. |
| Text was sent but is missing | An app can filter input after accepting it. Check the target before pasting another copy. |
| Paste not confirmed | The reply timed out or the connection was interrupted. Check the field before pasting manually. For clipboard insertion, Voxa waits two seconds. A late refusal opens the result for copying unless you've started another dictation. |
| Voxa asks you to check the ending | It transcribed a possible trailing word separately. Review and copy the text manually. |
| The editor is unavailable | Check the selected model, local service or provider key. Voxa uses the transcript and dictionary without switching providers. |

If direct insertion and IBus are unavailable, Voxa can use a field's own paste action. This requires an empty clipboard or up to 1 MiB of plain text. Voxa waits 500 ms after the application responds before restoring the previous text. A new copy takes priority. If the app hangs, the transcript may remain on the clipboard until the app responds or you copy something else. Clipboard managers can save it in their history.

## Files and recovery

The paths below use the default XDG directories.

| Location | Contents |
| --- | --- |
| `~/.config/voxa/language` | `ru` or `en`. Change it in the main window without restarting. |
| `~/.config/voxa/models.json` | Model IDs, editor settings and custom server address. API keys are stored separately via `secret-tool`. |
| `~/.config/voxa/dictionary.json` | Personal spellings and pronunciations. The old `dictionary.txt` is read if the JSON file is absent. |
| `~/.local/share/voxa/` | Whisper weights |
| `~/.cache/voxa/` | Downloadable model catalogs |

If the dictionary cannot be read, editing it is disabled to protect the file. If model settings are unreadable, Voxa leaves them untouched and disables editing and automatic insertion. With Large v3 installed or `VOXA_MODEL` set, you can still transcribe and copy manually. Restore the settings file and restart the app.
