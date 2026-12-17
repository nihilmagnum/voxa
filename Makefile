APP_ID := io.github.nihilmagnum.Voxa
BIN_DIR := $(HOME)/.local/bin
DATA_DIR := $(or $(XDG_DATA_HOME),$(HOME)/.local/share)
CONFIG_DIR := $(or $(XDG_CONFIG_HOME),$(HOME)/.config)
ICON_DIR := $(DATA_DIR)/icons/hicolor/scalable/apps
DESKTOP_DIR := $(DATA_DIR)/applications
CARGO_TARGET_DIR ?= target

.PHONY: build install uninstall check

build:
	cargo build --release --locked --target-dir "$(CARGO_TARGET_DIR)" $(CARGO_FLAGS)

install: build
	install -Dm755 "$(CARGO_TARGET_DIR)/release/voxa-gigaam" "$(BIN_DIR)/voxa-gigaam"
	install -Dm755 "$(CARGO_TARGET_DIR)/release/voxa" "$(BIN_DIR)/voxa"
	install -Dm644 "$(APP_ID).svg" "$(ICON_DIR)/$(APP_ID).svg"
	desktop-file-install --dir="$(DESKTOP_DIR)" --set-key=Exec \
		--set-value='"$(BIN_DIR)/voxa"' "$(APP_ID).desktop"

uninstall:
	$(RM) "$(BIN_DIR)/voxa" "$(BIN_DIR)/voxa-gigaam" "$(ICON_DIR)/$(APP_ID).svg" "$(DESKTOP_DIR)/$(APP_ID).desktop"
	$(RM) "$(CONFIG_DIR)/autostart/$(APP_ID).desktop"

check:
	desktop-file-validate "$(APP_ID).desktop"
	/usr/bin/python3 -B -m unittest discover -s tests
	cargo fmt --all -- --check
	cargo clippy --locked --all-targets -- -D warnings
	cargo test --locked
	cargo test --locked --no-default-features
