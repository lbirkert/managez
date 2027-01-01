#!/bin/sh
# managez-agent installer for Linux, macOS and BSD.
#
# The server embeds its URL into this script before serving it. Usage:
#   curl -fsSL 'https://managez.example.com/api/agent/install.sh' | sudo sh -s -- \
#     --api-key 'MACHINE_API_KEY' --mode system
#
# The concrete OS and architecture are detected automatically on the target
# machine. Windows machines use /api/agent/install.ps1 instead.
#
# The installer tries to download a prebuilt GitHub release binary first. If
# none is available it downloads the server's agent source archive and builds
# the agent locally with Rust (binaries are never uploaded to the server).
#
# Modes:
#   system          Runs as root; systemd service (Linux) or launchd daemon (macOS).
#   user            Runs without root; user systemd service or launchd agent.
#   transient       Test run without root; no config/files, removed on stop.
#   transient-root  Test run as root; no config/files, enables host auto-setup.
#
# The installed `managez-agent` command is a small launcher script. On every
# start it asks the server for the current agent version, downloads or builds
# that matching binary in a fresh temp directory, and runs it. No cache is kept.
set -eu

SERVER='{{SERVER_URL}}'
API_KEY=""
NAME=""
BINARY=""
BINARY_URL=""
MODE="system"
VNC_TARGET=""
REPO_URL="${MANAGEZ_REPO_URL:-https://github.com/lbirkert/managez.git}"
RELEASE_BASE_URL="${MANAGEZ_RELEASE_BASE_URL:-https://github.com/lbirkert/managez/releases/download}"
VERSION=""

usage() {
	cat <<'EOF'
Install and enroll the managez agent.

Options:
  --api-key KEY       Machine API key from the dashboard (required)
                      (--token is accepted as an alias)
  --mode MODE         How the agent runs:
                        system          root system service (systemd/launchd), default
                        user            non-root user service (systemd --user/LaunchAgent)
                        transient       test run; no install/config, removed on stop
                        transient-root  like transient, but runs as root (sudo)
  --name NAME         Optional friendly name for this machine
  --vnc-target ADDR   Local VNC server address (default: 127.0.0.1:5900)
  --binary PATH       Use a local managez-agent binary instead of downloading/building
  --binary-url URL    Download the binary from a custom URL
  -h, --help          Show this help

The server URL is embedded in this script automatically.
EOF
}

while [ $# -gt 0 ]; do
	case "$1" in
		--api-key|--token)
			[ $# -ge 2 ] || { echo "error: $1 needs a value" >&2; exit 2; }
			API_KEY="$2"
			shift 2
			;;
		--name)
			[ $# -ge 2 ] || { echo "error: --name needs a value" >&2; exit 2; }
			NAME="$2"
			shift 2
			;;
		--mode)
			[ $# -ge 2 ] || { echo "error: --mode needs a value" >&2; exit 2; }
			MODE="$2"
			shift 2
			;;
		--vnc-target)
			[ $# -ge 2 ] || { echo "error: --vnc-target needs a value" >&2; exit 2; }
			VNC_TARGET="$2"
			shift 2
			;;
		--binary)
			[ $# -ge 2 ] || { echo "error: --binary needs a value" >&2; exit 2; }
			BINARY="$2"
			shift 2
			;;
		--binary-url)
			[ $# -ge 2 ] || { echo "error: --binary-url needs a value" >&2; exit 2; }
			BINARY_URL="$2"
			shift 2
			;;
		-h|--help)
			usage
			exit 0
			;;
		*)
			echo "error: unknown argument: $1" >&2
			usage >&2
			exit 2
			;;
	esac
done

if [ -z "$API_KEY" ]; then
	echo "error: --api-key is required" >&2
	usage >&2
	exit 2
fi

case "$SERVER" in
	""|*"{"*)
		echo "error: this installer must be downloaded from a managez server" >&2
		exit 1
		;;
esac

case "$MODE" in
	system|user|transient|transient-root) ;;
	*)
		echo "error: invalid --mode: $MODE (expected system, user, transient or transient-root)" >&2
		exit 2
		;;
esac

SERVER="${SERVER%/}"

case "$(uname -s)" in
	Linux) HOST_OS="linux" ;;
	Darwin) HOST_OS="macos" ;;
	FreeBSD|OpenBSD|NetBSD|DragonFly) HOST_OS="bsd" ;;
	*)
		echo "error: unsupported operating system: $(uname -s)" >&2
		exit 1
		;;
esac

case "$(uname -m)" in
	x86_64|amd64) ARCH="x86_64" ;;
	aarch64|arm64) ARCH="aarch64" ;;
	armv7l|armv7) ARCH="armv7" ;;
	*)
		echo "error: unsupported architecture: $(uname -m)" >&2
		exit 1
		;;
esac

FULL_TARGET="${HOST_OS}-${ARCH}"
case "$FULL_TARGET" in
	linux-x86_64|linux-aarch64|linux-armv7|macos-aarch64|macos-x86_64|bsd-x86_64|bsd-aarch64) ;;
	*)
		echo "error: unsupported platform: $FULL_TARGET" >&2
		exit 1
		;;
esac

case "$MODE" in
	system)
		if [ "$(id -u)" -ne 0 ]; then
			echo "error: --mode system must run as root (use sudo)" >&2
			exit 1
		fi
		BIN_PATH="/usr/local/bin/managez-agent"
		CONFIG_PATH="/etc/managez/agent.json"
		;;
	user)
		if [ -z "${HOME:-}" ]; then
			echo "error: HOME must be set for --mode $MODE" >&2
			exit 1
		fi
		BIN_PATH="$HOME/.local/bin/managez-agent"
		CONFIG_PATH="${XDG_CONFIG_HOME:-$HOME/.config}/managez/agent.json"
		;;
	transient-root)
		if [ "$(id -u)" -ne 0 ]; then
			echo "error: --mode transient-root must run as root (use sudo)" >&2
			exit 1
		fi
		BIN_PATH=""
		CONFIG_PATH=""
		;;
	transient)
		BIN_PATH=""
		CONFIG_PATH=""
		;;
esac

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/managez-agent-install.XXXXXX")"
LAUNCHER_TMP=""
cleanup() {
	rm -rf "$WORK_DIR"
	if [ -n "$LAUNCHER_TMP" ]; then
		rm -f "$LAUNCHER_TMP"
	fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

TMP_BIN="$WORK_DIR/managez-agent"

http_get_text() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "$1" 2>/dev/null
	elif command -v wget >/dev/null 2>&1; then
		wget -qO- "$1" 2>/dev/null
	else
		return 1
	fi
}

http_get_file() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "$1" -o "$2" 2>/dev/null
	elif command -v wget >/dev/null 2>&1; then
		wget -qO "$2" "$1" 2>/dev/null
	else
		return 1
	fi
}

VERSION="$(http_get_text "$SERVER/api/agent/version/$FULL_TARGET" || true)"
case "$VERSION" in
	''|*[!0-9A-Za-z._+-]*)
		echo "error: could not determine the agent version from $SERVER" >&2
		exit 1
		;;
esac
RELEASE_VERSION="${VERSION%%+*}"

binary_version_matches() {
	OUTPUT="$("$1" --version 2>/dev/null || true)"
	case "$OUTPUT" in
		*"$VERSION"*) return 0 ;;
		*) return 1 ;;
	esac
}

try_download() {
	rm -f "$TMP_BIN"
	if http_get_file "$1" "$TMP_BIN" && [ -s "$TMP_BIN" ]; then
		return 0
	fi
	rm -f "$TMP_BIN"
	return 1
}

extract_source_zip() {
	destination="$1"
	archive="$2"
	mkdir -p "$destination"
	if command -v unzip >/dev/null 2>&1; then
		(cd "$destination" && unzip -q "$archive")
	elif command -v busybox >/dev/null 2>&1; then
		(cd "$destination" && busybox unzip -q "$archive")
	else
		echo "error: unzip is required to extract $archive" >&2
		return 1
	fi
}

build_from_server_source() {
	if ! command -v cargo >/dev/null 2>&1; then
		echo "warning: cargo not found, cannot compile the agent from the server source archive" >&2
		return 1
	fi
	echo "No prebuilt managez-agent for $FULL_TARGET v$VERSION; compiling the server source archive locally with Rust..." >&2
	SRC_DIR="$WORK_DIR/src"
	ARCHIVE="$WORK_DIR/source.zip"
	if ! http_get_file "$SERVER/api/agent/source.zip" "$ARCHIVE" || [ ! -s "$ARCHIVE" ]; then
		echo "error: failed to download the agent source archive from $SERVER" >&2
		return 1
	fi
	if ! extract_source_zip "$SRC_DIR" "$ARCHIVE"; then
		return 1
	fi
	CARGO_TARGET_DIR="$WORK_DIR/cargo-target"
	MANAGEZ_BUILD_VERSION="$VERSION"
	export CARGO_TARGET_DIR MANAGEZ_BUILD_VERSION
	if ! cargo build --quiet --release --manifest-path "$SRC_DIR/Cargo.toml" -p managez-agent; then
		return 1
	fi
	BUILT="$CARGO_TARGET_DIR/release/managez-agent"
	if [ ! -f "$BUILT" ]; then
		echo "error: cargo build did not produce $BUILT" >&2
		return 1
	fi
	cp "$BUILT" "$TMP_BIN"
	chmod 0755 "$TMP_BIN"
	if ! binary_version_matches "$TMP_BIN"; then
		echo "error: compiled agent version does not match server version $VERSION" >&2
		rm -f "$TMP_BIN"
		return 1
	fi
}

try_release_download() {
	for release_base in "${RELEASE_BASE_URL%/}/v${RELEASE_VERSION}" "${RELEASE_BASE_URL%/}/main-nightly"; do
		if try_download "$release_base/managez-agent-${FULL_TARGET}"; then
			chmod 0755 "$TMP_BIN" 2>/dev/null || true
			if binary_version_matches "$TMP_BIN"; then
				return 0
			fi
			rm -f "$TMP_BIN"
		fi
	done
	return 1
}

if [ -n "$BINARY" ]; then
	if [ ! -f "$BINARY" ]; then
		echo "error: binary not found: $BINARY" >&2
		exit 1
	fi
	cp "$BINARY" "$TMP_BIN"
elif [ -n "$BINARY_URL" ]; then
	if ! try_download "$BINARY_URL"; then
		echo "error: failed to download agent from $BINARY_URL" >&2
		exit 1
	fi
else
	if [ -n "$RELEASE_BASE_URL" ] && try_release_download; then
		echo "Downloaded managez-agent ${VERSION} (${FULL_TARGET}) from release."
	elif build_from_server_source; then
		:
	else
		echo "error: could not obtain a managez-agent binary for $FULL_TARGET v$VERSION." >&2
		echo "Install Rust (https://rustup.rs) and unzip, or pass --binary PATH." >&2
		exit 1
	fi
fi

chmod 0755 "$TMP_BIN"

if [ "$MODE" = "transient" ] || [ "$MODE" = "transient-root" ]; then
	echo "Starting transient managez-agent (no config or files are kept)..."
	set -- transient --server "$SERVER" --api-key "$API_KEY"
	if [ -n "$NAME" ]; then
		set -- "$@" --name "$NAME"
	fi
	if [ -n "$VNC_TARGET" ]; then
		set -- "$@" --vnc-target "$VNC_TARGET"
	fi
	"$TMP_BIN" "$@"
	exit $?
fi

echo "Enrolling agent with ${SERVER}..."
set -- enroll --server "$SERVER" --api-key "$API_KEY" --config "$CONFIG_PATH"
if [ -n "$NAME" ]; then
	set -- "$@" --name "$NAME"
fi
if [ -n "$VNC_TARGET" ]; then
	set -- "$@" --vnc-target "$VNC_TARGET"
fi
"$TMP_BIN" "$@"

sh_quote() {
	escaped=$(printf '%s' "$1" | sed "s/'/'\\\\''/g")
	printf "'%s'" "$escaped"
}
SERVER_Q=$(sh_quote "$SERVER")
TARGET_Q=$(sh_quote "$FULL_TARGET")
CONFIG_Q=$(sh_quote "$CONFIG_PATH")
RELEASE_Q=$(sh_quote "$RELEASE_BASE_URL")
REPO_Q=$(sh_quote "$REPO_URL")
LAUNCHER_TMP="$(mktemp "${TMPDIR:-/tmp}/managez-agent-launcher.XXXXXX")"
cat >"$LAUNCHER_TMP" <<EOF
#!/bin/sh
# managez-agent launcher: fetches/builds the server-matching agent on every start (no cache).
set -eu

SERVER_URL=$SERVER_Q
TARGET=$TARGET_Q
CONFIG_PATH=$CONFIG_Q
RELEASE_BASE_URL=$RELEASE_Q
REPO_URL=$REPO_Q

if [ "\$#" -eq 0 ]; then
	set -- run --config "\$CONFIG_PATH"
fi

WORK_DIR=""
cleanup() {
	if [ -n "\$WORK_DIR" ]; then
		rm -rf "\$WORK_DIR"
	fi
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

http_text() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "\$1" 2>/dev/null
	elif command -v wget >/dev/null 2>&1; then
		wget -qO- "\$1" 2>/dev/null
	else
		return 1
	fi
}

http_file() {
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "\$1" -o "\$2" 2>/dev/null
	elif command -v wget >/dev/null 2>&1; then
		wget -qO "\$2" "\$1" 2>/dev/null
	else
		return 1
	fi
}

binary_version_matches() {
	OUTPUT="\$("\$1" --version 2>/dev/null || true)"
	case "\$OUTPUT" in
		*"\$VERSION"*) return 0 ;;
		*) return 1 ;;
	esac
}

build_source() {
	if ! command -v cargo >/dev/null 2>&1; then
		return 1
	fi
	SRC="\$WORK_DIR/src"
	ARCHIVE="\$WORK_DIR/source.zip"
	mkdir -p "\$SRC"
	if ! http_file "\$SERVER_URL/api/agent/source.zip" "\$ARCHIVE" || [ ! -s "\$ARCHIVE" ]; then
		return 1
	fi
	if command -v unzip >/dev/null 2>&1; then
		(cd "\$SRC" && unzip -q "\$ARCHIVE") || return 1
	elif command -v busybox >/dev/null 2>&1; then
		(cd "\$SRC" && busybox unzip -q "\$ARCHIVE") || return 1
	else
		return 1
	fi
	if CARGO_TARGET_DIR="\$WORK_DIR/cargo-target" MANAGEZ_BUILD_VERSION="\$VERSION" cargo build --quiet --release --manifest-path "\$SRC/Cargo.toml" -p managez-agent; then
		if [ -f "\$WORK_DIR/cargo-target/release/managez-agent" ]; then
			cp "\$WORK_DIR/cargo-target/release/managez-agent" "\$BIN"
			return 0
		fi
	fi
	return 1
}

while :; do
	WORK_DIR="\$(mktemp -d "\${TMPDIR:-/tmp}/managez-agent-run.XXXXXX")"
	BIN="\$WORK_DIR/managez-agent"
	VERSION="\$(http_text "\$SERVER_URL/api/agent/version/\$TARGET" || true)"
	case "\$VERSION" in
		''|*[!0-9A-Za-z._+-]*)
			echo "managez-agent: could not determine agent version from \$SERVER_URL" >&2
			exit 1
			;;
	esac

	RELEASE_VERSION="\${VERSION%%+*}"
	downloaded=0
	if [ -n "\$RELEASE_BASE_URL" ]; then
		for release_base in "\${RELEASE_BASE_URL%/}/v\$RELEASE_VERSION" "\${RELEASE_BASE_URL%/}/main-nightly"; do
			if http_file "\$release_base/managez-agent-\$TARGET" "\$BIN" && [ -s "\$BIN" ]; then
				chmod 0755 "\$BIN" 2>/dev/null || true
				if binary_version_matches "\$BIN"; then
					downloaded=1
					break
				fi
				rm -f "\$BIN"
			fi
		done
	fi
	if [ "\$downloaded" -eq 0 ]; then
		rm -f "\$BIN"
		if build_source && [ -s "\$BIN" ]; then
			chmod 0755 "\$BIN" 2>/dev/null || true
			if binary_version_matches "\$BIN"; then
				downloaded=1
			else
				rm -f "\$BIN"
			fi
		fi
	fi
	if [ "\$downloaded" -eq 0 ] || [ ! -s "\$BIN" ]; then
		echo "managez-agent: failed to obtain agent \$VERSION for \$TARGET" >&2
		exit 1
	fi
	chmod 0755 "\$BIN"

	set +e
	MANAGEZ_AGENT_LAUNCHER=1 "\$BIN" "\$@"
	AGENT_EXIT="\$?"
	set -e
	rm -rf "\$WORK_DIR"
	WORK_DIR=""
	if [ "\$AGENT_EXIT" -eq 75 ]; then
		echo "managez-agent: update requested; fetching a fresh agent binary..." >&2
		continue
	fi
	exit "\$AGENT_EXIT"
done
EOF
mkdir -p "$(dirname "$BIN_PATH")"
if command -v install >/dev/null 2>&1; then
	install -m 0755 "$LAUNCHER_TMP" "$BIN_PATH"
else
	cp "$LAUNCHER_TMP" "$BIN_PATH"
	chmod 0755 "$BIN_PATH"
fi
rm -f "$LAUNCHER_TMP"
LAUNCHER_TMP=""

if [ "$HOST_OS" = "macos" ]; then
	if [ "$MODE" = "system" ]; then
		PLIST="/Library/LaunchDaemons/com.managez.agent.plist"
		LOG_FILE="/var/log/managez-agent.log"
		DOMAIN="system"
		LAUNCH_LABEL="system/com.managez.agent"
		mkdir -p /Library/LaunchDaemons /var/log
	else
		PLIST="$HOME/Library/LaunchAgents/com.managez.agent.plist"
		LOG_FILE="$HOME/Library/Logs/managez-agent.log"
		DOMAIN="gui/$(id -u)"
		LAUNCH_LABEL="gui/$(id -u)/com.managez.agent"
		mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
	fi
	cat >"$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>com.managez.agent</string>
	<key>ProgramArguments</key>
	<array>
		<string>$BIN_PATH</string>
		<string>run</string>
		<string>--config</string>
		<string>$CONFIG_PATH</string>
	</array>
	<key>RunAtLoad</key>
	<true/>
	<key>KeepAlive</key>
	<true/>
	<key>StandardOutPath</key>
	<string>$LOG_FILE</string>
	<key>StandardErrorPath</key>
	<string>$LOG_FILE</string>
</dict>
</plist>
EOF
	launchctl bootout "$DOMAIN" "$PLIST" >/dev/null 2>&1 || true
	if ! launchctl bootstrap "$DOMAIN" "$PLIST" >/dev/null 2>&1; then
		launchctl unload "$PLIST" >/dev/null 2>&1 || true
		launchctl load -w "$PLIST"
	fi
	launchctl kickstart -k "$LAUNCH_LABEL" >/dev/null 2>&1 || true
	if [ "$MODE" = "system" ]; then
		echo "managez-agent is installed, enrolled, and running under launchd (system daemon)."
	else
		echo "managez-agent is installed, enrolled, and running under launchd (user agent)."
	fi
	echo "Logs: tail -f $LOG_FILE"
elif [ "$MODE" = "user" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
	UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
	mkdir -p "$UNIT_DIR"
	cat >"$UNIT_DIR/managez-agent.service" <<EOF
[Unit]
Description=managez host agent (user)
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart="$BIN_PATH" run --config "$CONFIG_PATH"
Restart=always
RestartSec=5

[Install]
WantedBy=default.target
EOF
	systemctl --user daemon-reload
	systemctl --user enable managez-agent.service >/dev/null 2>&1 || true
	systemctl --user restart managez-agent.service
	echo "managez-agent is installed, enrolled, and running as a user systemd service."
	echo "Tip: enable lingering to start at boot without a login session: sudo loginctl enable-linger $(id -un)"
	echo "Logs: journalctl --user -u managez-agent -f"
elif [ "$MODE" = "system" ] && command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
	cat >/etc/systemd/system/managez-agent.service <<EOF
[Unit]
Description=managez host agent
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=$BIN_PATH run --config $CONFIG_PATH
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF
	systemctl daemon-reload
	systemctl enable managez-agent.service >/dev/null 2>&1 || true
	systemctl restart managez-agent.service
	echo "managez-agent is installed, enrolled, and running under systemd (system service)."
	echo "Logs: journalctl -u managez-agent -f"
else
	echo "managez-agent is installed and enrolled."
	echo "A suitable service manager was not detected. Start it manually:"
	echo "  \"$BIN_PATH\" run --config \"$CONFIG_PATH\""
fi
