# Voxa

Локальная диктовка на русском и английском для GNOME Wayland. Интерфейс на GTK4, распознавание через Whisper, бережная правка через локальную Ollama. Для записи нужен `parecord` и звуковой сервер PulseAudio или PipeWire с поддержкой PulseAudio.

## Сборка

Нужны Rust с Cargo, компилятор C++, CMake, Clang с libclang, pkg-config, заголовки GTK4, Vulkan и glslc. В Ubuntu зависимости сборки и записи можно установить так.

```sh
sudo apt install build-essential cmake clang libclang-dev pkg-config libgtk-4-dev libvulkan-dev glslc pulseaudio-utils
cargo build --release --locked
```

Для сборки без Vulkan добавьте `--no-default-features`. Переменная `VOXA_CPU=1` запускает распознавание на CPU и запрашивает у Ollama обработку на CPU.

## Запуск

1. Поместите мультиязычную [Whisper large-v3 в формате whisper.cpp](https://huggingface.co/ggerganov/whisper.cpp/blob/main/ggml-large-v3.bin) в `~/.local/share/voxa/ggml-large-v3.bin` или укажите её путь через `VOXA_MODEL` при запуске. Можно использовать символическую ссылку на существующую модель.
2. Запустите локальную Ollama на `127.0.0.1:11434` и один раз загрузите модель командой `ollama pull qwen3.5:9b`. Если Ollama недоступна, Voxa покажет исходную расшифровку для ручного копирования.
3. Установите приложение вместе с записью меню. Она нужна GNOME для назначения горячих клавиш.

```sh
install -Dm755 target/release/voxa "$HOME/.local/bin/voxa"
mkdir -p "$HOME/.local/share/applications"
sed "s|^Exec=.*|Exec=$HOME/.local/bin/voxa|" io.github.nihilmagnum.Voxa.desktop \
  > "$HOME/.local/share/applications/io.github.nihilmagnum.Voxa.desktop"
"$HOME/.local/bin/voxa"
```

При первом запуске разрешите горячие клавиши в диалоге GNOME. Voxa предлагает **Ctrl+Alt+V** для удержания и **Ctrl+Alt+B** для начала и завершения двумя нажатиями. Фактические сочетания показывает окно. Кнопка записи работает отдельно от системных сочетаний.

После запуска переведите фокус в нужное поле. В многострочном редакторе с доступным прямым вводом Voxa вставит текст через AT-SPI. В однострочных полях и при смене фокуса используйте «Копировать». Режим `voxa --probe` позволяет проверить вставку фразы «Проверка Voxa» без микрофона и моделей. Перед проверкой закройте обычное окно Voxa.

Личный словарь задаётся по одному написанию на строку. «Сохранить» записывает только словарь в `~/.config/voxa/dictionary.txt`. До сохранения изменения действуют в текущем окне. При диктовке до 30 секунд словарь также служит подсказкой Whisper. В более длинной записи он уточняет написание только после успешной правки.

Voxa держит запись в памяти до завершения распознавания. При сбое процесса Vulkan приложение повторяет распознавание на CPU. Для правки Voxa передаёт расшифровку локальной Ollama. Если редактор меняет лексику за пределами допустимых исправлений, Voxa оставляет исходную расшифровку для ручного копирования. Новый сеанс очищает предыдущий результат в окне.

## Проверка

```sh
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

Для тестов с моделями задайте `VOXA_MODEL` и `VOXA_AUDIO` (тестовая запись со словом «привет», mono float32 little-endian 16 кГц) и выполните `cargo test --locked -- --include-ignored`. Для сравнения моделей на синтетических примерах используйте `VOXA_TERMS=RabbitMQ cargo run --example replay -- sample.raw` с тем же форматом. Этот пример выводит тестовый текст в терминал.

[Результаты проверок](docs/verification.md) · [Спецификация](docs/spec.md) · [Глоссарий](GLOSSARY.md)
