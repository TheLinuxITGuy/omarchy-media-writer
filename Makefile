# Omarchy Media Writer
#
#   make                  build (as your normal user)
#   sudo make install     install to /usr/local
#   sudo make uninstall   remove it again
#   make install-user     install to ~/.local instead, no sudo
#   make uninstall-user
#   make test
#   sudo make test-drive  write, verify and restore a stand-in USB drive
#
# Packagers: install honours DESTDIR= and PREFIX=.

PREFIX ?= /usr/local
DESTDIR ?=

# The Blood compiler and the Clang that finds wgpu-native. By default they are
# downloaded into .toolchain (see scripts/toolchain.sh); set both to use your own.
TOOLCHAIN := $(CURDIR)/.toolchain
BLOOD ?= $(TOOLCHAIN)/blood/blood
CLANG ?= $(TOOLCHAIN)/bin/clang
RUN_BLOOD = BLOOD_TOOLCHAIN=local BLOOD_CC='$(CLANG)' '$(BLOOD)'

BIN := omarchy-media-writer
APPS := $(DESTDIR)$(PREFIX)/share/applications
ICONS := $(DESTDIR)$(PREFIX)/share/icons/hicolor
# What the menu entry and icon were called before version 0.2.0.
OLD_ID := io.github.thelinuxitguy.OmarchyMediaWriter
OLD_FILES := $(APPS)/$(OLD_ID).desktop $(ICONS)/scalable/apps/$(OLD_ID).svg

.PHONY: all toolchain build test lint test-drive install uninstall install-user uninstall-user clean distclean

all: build

toolchain:
ifeq ($(BLOOD),$(TOOLCHAIN)/blood/blood)
	@scripts/toolchain.sh '$(TOOLCHAIN)'
endif

build: toolchain
	@mkdir -p build
	$(RUN_BLOOD) build -o build/$(BIN)

test: toolchain
	$(RUN_BLOOD) test

lint: toolchain
	$(RUN_BLOOD) check
	$(RUN_BLOOD) lint

# Needs root, a running UDisks2, and a build made as your normal user.
test-drive:
	@test -x build/$(BIN) || { echo "Run 'make' first, as your normal user."; exit 1; }
	scripts/test-drive.py

# install never builds, so "sudo make install" can't leave root-owned files in build/.
install:
	@test -x build/$(BIN) || { echo "Run 'make' first, as your normal user."; exit 1; }
	install -Dm755 build/$(BIN) $(DESTDIR)$(PREFIX)/bin/$(BIN)
	install -d $(APPS)
	sed 's|^Exec=$(BIN)|Exec=$(PREFIX)/bin/$(BIN)|' data/$(BIN).desktop > $(APPS)/$(BIN).desktop
	chmod 644 $(APPS)/$(BIN).desktop
	install -Dm644 data/$(BIN).svg $(ICONS)/scalable/apps/$(BIN).svg
	rm -f $(OLD_FILES)
	@if [ -z "$(DESTDIR)" ]; then \
		update-desktop-database -q $(APPS) 2>/dev/null || true; \
		gtk-update-icon-cache -q -t $(ICONS) 2>/dev/null || true; \
	fi

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/$(BIN) $(APPS)/$(BIN).desktop $(ICONS)/scalable/apps/$(BIN).svg $(OLD_FILES)
	@if [ -z "$(DESTDIR)" ]; then \
		update-desktop-database -q $(APPS) 2>/dev/null || true; \
		gtk-update-icon-cache -q -t $(ICONS) 2>/dev/null || true; \
	fi

install-user:
	$(MAKE) install PREFIX=$(HOME)/.local

uninstall-user:
	$(MAKE) uninstall PREFIX=$(HOME)/.local

clean:
	rm -rf build

distclean: clean
	rm -rf .toolchain
