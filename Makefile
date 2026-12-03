# Safay build commands. A thin layer over cargo and scripts/: those stay the source of truth (docs/DEVELOPMENT.md), so
# every target runs the same command the docs and CI use. `make` alone lists the targets.
SHELL := /bin/bash
.DEFAULT_GOAL := help
.DELETE_ON_ERROR:

PYTHON ?= python3
CARGO ?= cargo
NSH := $(PYTHON) scripts/nsh.py
# No .pyc files: the scripts import each other, which would otherwise leave scripts/__pycache__ in the tree.
export PYTHONDONTWRITEBYTECODE := 1

NAME := $(shell $(PYTHON) -c 'import json; print(json.load(open("nsh.json"))["name"])')
VERSION := $(shell $(PYTHON) -c 'import json; print(json.load(open("nsh.json"))["version"])')
BUILD := $(shell $(PYTHON) -c 'import json; print(json.load(open("nsh.json"))["build"])')
ID := $(shell $(PYTHON) -c 'import json; print(json.load(open("nsh.json"))["id"])')

# The native UI test target is the host's own.
UNAME := $(shell uname -s)
ifeq ($(UNAME),Darwin)
  HOST_TARGET := macos
  APP := build/macos/debug/$(NAME).app
  APP_BIN := $(APP)/Contents/MacOS/$(NAME)
  HOST_TRIPLE := $(shell uname -m | sed 's/arm64/aarch64/')-apple-darwin
else ifeq ($(UNAME),Linux)
  HOST_TARGET := linux
  HOST_TRIPLE := $(shell uname -m)-unknown-linux-gnu
else
  HOST_TARGET := windows
  HOST_TRIPLE := x86_64-pc-windows-msvc
endif

.PHONY: help all ci build build-release run preview fmt fmt-check lint nsh-features raycast check test test-ui test-native screenshots \
	package package-adhoc package-release open icloud-check release release-android update-keygen nsh-ready nsh-install nsh-update audit clean clean-all \
	android android-run ios ios-run ios-simulator ios-simulator-run site site-shots site-serve site-deploy

help: ## List the targets
	@echo "$(NAME) $(VERSION) ($(BUILD)) build commands"
	@awk 'BEGIN { FS = ":.*## " } \
		/^##@ / { printf "\n%s\n", substr($$0, 5); next } \
		/^[a-zA-Z0-9_-]+:.*## / { printf "  make %-16s %s\n", $$1, $$2 }' $(MAKEFILE_LIST)

##@ Everyday

all: ci package ## Everything CI runs, then the development package

ci: nsh-ready fmt-check lint test check test-ui test-native ## The CI sequence (.github/workflows/desktop.yml) on this host

build: ## Debug build (cargo build)
	$(CARGO) build --locked

build-release: ## Release build of the binary only (no bundle; see package-release)
	$(CARGO) build --release --locked

# Linux: the desktop entry NSH's runner writes takes its icon from `<app ID>.png` beside the executable, where a package
# puts it (scripts/package.py): notifications, the launcher and window lists show it.
ifeq ($(UNAME),Linux)
DEBUG_ICON := target/debug/$(shell $(PYTHON) -c 'import json; print(json.load(open("nsh.json"))["id"])').debug.png
$(DEBUG_ICON): assets/icon.png
	@mkdir -p $(dir $@) && cp $< $@
endif

run: $(DEBUG_ICON) ## Run with the real local vault (debug build; development data directory)
	$(CARGO) run --locked

preview: $(DEBUG_ICON) ## Run with an in-memory vault, discarded on quit; never touches the keychain
	$(CARGO) run --locked -- --preview

##@ Checks and tests

fmt: ## Format the code
	$(CARGO) fmt --all

fmt-check: ## Check formatting only
	$(CARGO) fmt --all -- --check

lint: nsh-features ## clippy, warnings as errors; the launcher integrations' generated text and script are current
	$(CARGO) clippy --workspace --all-targets --locked -- -D warnings
	python3 scripts/integrations.py --check

# The UI tests' hosts and `cargo test` (through dev-dependencies) always have NSH's `svg`; only the app's own build
# shows whether the platform crate turns it on. Without it every icon and the countdown ring draw nothing.
nsh-features: ## the app's build links the NSH features it needs (svg)
	@$(CARGO) tree --locked -e normal,features -i nsh-core --prefix none | grep -q 'nsh-core feature "svg"' \
		|| { echo "NSH is built without svg: add it to the nsh-platform-* features in Cargo.toml" >&2; exit 1; }

raycast: ## build and lint the Raycast / Tinycast extension (integrations/raycast; needs Node)
	python3 scripts/integrations.py
	cd integrations/raycast && npm ci && npx ray build -e dist -o dist && npx eslint src && npx prettier --check src

check: nsh-ready ## nsh check: cargo check plus the TS tests against the generated types
	$(NSH) check

test: ## cargo test: unit, golden, cloud and headless UI tests
	$(CARGO) test --workspace --locked

test-ui: nsh-ready ## nsh test, headless
	$(NSH) test App.test.tsx

test-native: nsh-ready ## nsh test on this host's native UI (opens windows)
	$(NSH) test App.test.tsx --target $(HOST_TARGET)

screenshots: nsh-ready ## Capture every page into docs/screenshots (macOS, takes the foreground; screen must be unlocked)
	$(NSH) test previews/screenshots.test.tsx --target macos --foreground

audit: ## cargo-deny advisories and licenses for this host's platform (needs cargo-deny and the network)
	@command -v cargo-deny >/dev/null || { echo "cargo-deny is not installed: cargo install --locked cargo-deny"; exit 1; }
	@metadata=$$(mktemp -t safay-metadata.XXXXXX) && trap 'rm -f "$$metadata"' EXIT && \
		$(CARGO) metadata --format-version 1 --filter-platform $(HOST_TRIPLE) --locked > "$$metadata" && \
		$(CARGO) deny --metadata-path "$$metadata" --target $(HOST_TRIPLE) --locked check advisories licenses

##@ Packages and release

package: ## Development package in build/<system>/debug: Apple Development + profile (iCloud Development), ad-hoc without them
	$(PYTHON) scripts/package.py

package-adhoc: ## Development package signed ad-hoc (no iCloud)
	SAFAY_DEVELOPMENT_IDENTITY=- $(PYTHON) scripts/package.py

package-release: ## Release package and zip in build/<system>/release: Developer ID, Hardened Runtime (not notarized)
	$(PYTHON) scripts/package.py --release

open: ## Open the development package (make package first)
	@test -d "$(APP)" || { echo "No package yet: make package"; exit 1; }
	open "$(APP)"

icloud-check: ## The development package's CloudKit access (read-only; prints the account and backup state)
	@test -x "$(APP_BIN)" || { echo "No package yet: make package"; exit 1; }
	"$(APP_BIN)" --icloud-check

release: ## Tests, then a notarized app, zip, DMG, update archive and manifest in build/dist (uploads nothing)
	$(PYTHON) scripts/release.py

release-android: nsh-ready ## Tests, then the Android APKs, one per ABI (app-signing key), and App Bundle (upload key) in build/dist
	$(PYTHON) scripts/release.py --android

update-keygen: nsh-ready ## Create the update-signing key: make update-keygen KEY=~/Documents/Developer/safay-update
	@test -n "$(KEY)" || { echo "Set KEY to the path without extension, outside the repository"; exit 1; }
	@case "$(abspath $(KEY))" in "$(CURDIR)"/*) echo "KEY must be outside the repository"; exit 1;; esac
	$(NSH) keygen "$(KEY)"
	@echo "Next: local.toml [release] update_key = \"$(KEY).secret\"; scripts/package.py UPDATE_PUBLIC_KEY = the .pub content"

##@ Phones and tablets (development)

# Like the desktop's development package, these carry the development app ID, so they never share data with a release.
# The Java classes Android's APIs need of the app (android/java), as the dex nsh.json lists. javac and d8 come from the
# JDK and the Android SDK.
ANDROID_JAR := $(ANDROID_HOME)/platforms/android-36/android.jar
D8 := $(lastword $(sort $(wildcard $(ANDROID_HOME)/build-tools/*/d8)))
ANDROID_JAVA := $(shell find android/java -name '*.java' 2>/dev/null)
build/android/java/classes.dex: $(ANDROID_JAVA)
	@rm -rf build/android/java && mkdir -p build/android/java/classes
	javac -Xlint:-options -source 11 -target 11 -classpath "$(ANDROID_JAR)" -d build/android/java/classes $(ANDROID_JAVA)
	"$(D8)" --min-api 26 --lib "$(ANDROID_JAR)" --output build/android/java $$(find build/android/java/classes -name '*.class')

android: nsh-ready build/android/java/classes.dex ## Development APK in build/android/debug, signed with the debug key (needs the Android SDK and NDK)
	$(PYTHON) scripts/android.py

android-run: android ## Install it on every emulator and device online (or the one ANDROID_SERIAL names), and start it
	@serials="$${ANDROID_SERIAL:-$$(adb devices | awk 'NR > 1 && $$2 == "device" { print $$1 }')}"; \
	test -n "$$serials" || { echo "No Android emulator or device online"; exit 1; }; \
	failed=""; \
	for serial in $$serials; do \
		echo "$$serial: installing"; \
		adb -s "$$serial" install -r "build/android/debug/$(NAME).apk" >/dev/null \
			&& activity="$$(adb -s "$$serial" shell cmd package resolve-activity --brief -c android.intent.category.LAUNCHER $(ID).debug | tail -n 1 | tr -d '\r')" \
			&& adb -s "$$serial" shell am start -n "$$activity" >/dev/null \
			&& echo "$$serial: started" || failed="$$failed $$serial"; \
	done; \
	test -z "$$failed" || { echo "Failed on:$$failed"; exit 1; }

ios: nsh-ready ## Development app for iOS devices in build/ios/debug, signed with local.toml's identity and [ios] profile
	$(PYTHON) scripts/ios.py

ios-run: nsh-ready ## Build it, then install and start it on the connected iPhone or iPad
	$(PYTHON) scripts/ios.py --run

ios-simulator: nsh-ready ## Development app for the iOS simulator in build/ios-simulator/debug (needs Xcode)
	$(PYTHON) scripts/ios.py --simulator

ios-simulator-run: nsh-ready ## Build it, then install and start it in the booted simulator
	$(PYTHON) scripts/ios.py --simulator --run

##@ Website (safay.gicek.com)

SITE_DIST := build/site/dist
# Pinned so that a deploy never picks up an untested wrangler release. Installed under build/tools/ (npx's cache can
# miss workerd's platform binary); its usage telemetry is turned off.
WRANGLER_VERSION := 4.151.2
WRANGLER_DIR := build/tools/wrangler-$(WRANGLER_VERSION)
WRANGLER := WRANGLER_SEND_METRICS=false "$(CURDIR)/$(WRANGLER_DIR)/node_modules/.bin/wrangler"

site: ## Build the website into build/site/dist (site/build.py, standard library only)
	PYTHONDONTWRITEBYTECODE=1 $(PYTHON) site/build.py

site-shots: ## Refresh site/shots/*.webp and the logo sizes from docs/img and docs/screenshots (needs Pillow)
	PYTHONDONTWRITEBYTECODE=1 $(PYTHON) site/build.py --shots

site-serve: site ## Build and serve the website at http://localhost:8787
	$(PYTHON) -m http.server 8787 --directory "$(SITE_DIST)"

site-deploy: site ## Build and deploy the website to Cloudflare (site/wrangler.toml; signs in through the browser the first time)
	@test -x "$(WRANGLER_DIR)/node_modules/.bin/wrangler" || npm install --prefix "$(WRANGLER_DIR)" --no-save --no-audit --no-fund \
	    "wrangler@$(WRANGLER_VERSION)"
	cd build/site && $(WRANGLER) deploy

##@ NSH and housekeeping

# The targets that run the CLI build it only when there is none for the pinned commit (scripts/nsh.py checks).
nsh-ready:
	@$(NSH) --version >/dev/null 2>&1 || $(PYTHON) scripts/install_nsh.py

nsh-install: ## (Re)build the NSH CLI from the commit Cargo.lock pins
	$(PYTHON) scripts/install_nsh.py

nsh-update: ## Move to NSH main's latest commit, rebuild the CLI; then make all and review the NSH table in docs/ARCHITECTURE.md
	$(CARGO) update -p nsh-core
	$(PYTHON) scripts/install_nsh.py

clean: ## Delete packages and NSH's generated output; keeps compiled dependencies and the NSH CLI
	rm -rf build .nsh/out .nsh/test
	find scripts -name __pycache__ -type d -prune -exec rm -rf {} +

# Everything under .nsh is the CLI's output for this host except the NSH checkout, which is kept so the next build needs no fetch.
clean-all: clean ## Also cargo clean, the rest of .nsh (NSH CLI included) and the extension's node_modules; the next build rebuilds them
	$(CARGO) clean
	@if [ -d .nsh ]; then find .nsh -mindepth 1 -maxdepth 1 ! -name toolchain -exec rm -rf {} +; fi
	rm -rf .nsh/toolchain/source/target integrations/raycast/node_modules
