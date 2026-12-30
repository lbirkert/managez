#!/bin/sh
# mangez-agent installer for Linux, macOS and BSD.
#
# Usage:
#   curl -fsSL "$SERVER/api/agent/install.sh" | sudo sh -s -- \
#     --server "$SERVER" --token "$ENROLLMENT_TOKEN" --target linux \
#     --mode system [--name "my-box"]
#
# Target is the destination operating system (linux, macos or bsd); the
# installer detects the architecture itself. Windows machines use
# /api/agent/install.ps1 instead.
#
# The installer tries to download a prebuilt agent binary first (server binary
# endpoint or GitHub release). If none is available it builds the agent locally with
# Rust (the binary is never uploaded to the server).
#
# Modes:
#   system     Runs as root; installs a systemd service (Linux) or launchd daemon (macOS).
#   user       Runs without root; installs a user systemd service or launchd agent.
#   transient  Runs without root or a service; keeps no config or files and is
#              removed from the dashboard when stopped.
#
# The installed `mangez-agent` command is a small launcher script. On every
# start it asks the server for the current agent version, downloads or builds
# that matching binary, and runs it. No build cache is kept.
set -eu

SERVER=""
TOKEN=""
NAME=""
BINARY=""
BINARY_URL=""
TARGET=""
MODE="system"
VNC_TARGET=""
SOURCE_DIR=""
REPO_URL="${MANGEZ_REPO_URL:-https://github.com/lbirkert/mangez.git}"
RELEASE_BASE_URL="${MANGEZ_RELEASE_BASE_URL:-https://github.com/lbirkert/mangez/releases/download}"
VERSION=""

usage() {
	cat <<'EOF'
Install and enroll the mangez agent.

Options:
  --server URL        Base URL of the mangez server (required)
  --token TOKEN       One-time enrollment token (required)
  --target OS         Destination machine OS (required: linux, macos or bsd).
                      The machine architecture is detected automatically.
  --mode MODE         How the agent runs:
                        system          root system service (systemd/launchd), default
                        user            non-root user service (systemd --user/LaunchAgent)
                        transient       test run; no install/config, removed on stop
                        transient-root  like transient, but runs as root (sudo)
  --name NAME         Optional friendly name for this machine
  --vnc-target ADDR   Local VNC server address (default: 127.0.0.1:5900)
  --binary PATH       Use a local mangez-agent binary instead of downloading/building
  --binary-url URL    Download the binary from a custom URL
  --source-dir PATH   Build locally from a mangez git checkout (fresh, no cache)
  -h, --help          Show this help
EOF
}

while [ $# -gt 0 ]; do
	case "$1" in
		--server)
			[ $# -ge 2 ] || { echo "error: --server needs a value" >&2; exit 2; }
			SERVER="$2"
			shift 2
			;;
		--token)
			[ $# -ge 2 ] || { echo "error: --token needs a value" >&2; exit 2; }
			TOKEN="$2"
			shift 2
			;;
		--name)
			[ $# -ge 2 ] || { echo "error: --name needs a value" >&2; exit 2; }
			NAME="$2"
			shift 2
			;;
		--target)
			[ $# -ge 2 ] || { echo "error: --target needs a value" >&2; exit 2; }
			TARGET="$2"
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
		--source-dir)
			[ $# -ge 2 ] || { echo "error: --source-dir needs a value" >&2; exit 2; }
			SOURCE_DIR="$2"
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

if [ -z "$SERVER" ] || [ -z "$TOKEN" ] || [ -z "$TARGET" ]; then
	echo "error: --server, --token and --target are required" >&2
	usage >&2
	exit 2
fi

case "$MODE" in
	system|user|transient|transient-root) ;;
	*)
		echo "error: invalid --mode: $MODE (expected system, user, transient or transient-root)" >&2
		exit 2
		;;
esac

case "$TARGET" in
	linux|macos|bsd) ;;
	*)
		echo "error: invalid --target: $TARGET (expected linux, macos or bsd)" >&2
		echo "for Windows use /api/agent/install.ps1" >&2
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

if [ "$TARGET" != "$HOST_OS" ]; then
	echo "error: target $TARGET does not match this machine's OS ($HOST_OS)" >&2
	exit 1
fi

case "$(uname -m)" in
	x86_64|amd64) ARCH="x86_64" ;;
	aarch64|arm64) ARCH="aarch64" ;;
	armv7l|armv7) ARCH="armv7" ;;
	*)
		echo "error: unsupported architecture: $(uname -m)" >&2
		exit 1
		;;
esac

FULL_TARGET="${TARGET}-${ARCH}"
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
		BIN_PATH="/usr/local/bin/mangez-agent"
		CONFIG_PATH="/etc/mangez/agent.json"
		;;
	user)
		if [ -z "${HOME:-}" ]; then
			echo "error: HOME must be set for --mode $MODE" >&2
			exit 1
		fi
		BIN_PATH="$HOME/.local/bin/mangez-agent"
		CONFIG_PATH="${XDG_CONFIG_HOME:-$HOME/.config}/mangez/agent.json"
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

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mangez-agent-install.XXXXXX")"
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

TMP_BIN="$WORK_DIR/mangez-agent"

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

try_download() {
	rm -f "$TMP_BIN"
	if http_get_file "$1" "$TMP_BIN" && [ -s "$TMP_BIN" ]; then
		return 0
	fi
	rm -f "$TMP_BIN"
	return 1
}

build_local_checkout() {
	if ! command -v cargo >/dev/null 2>&1; then
		echo "warning: cargo not found, cannot build agent from $SOURCE_DIR" >&2
		return 1
	fi
	echo "Building mangez-agent from local source $SOURCE_DIR (fresh, no cache)..." >&2
	CARGO_TARGET_DIR="$WORK_DIR/cargo-target"
	export CARGO_TARGET_DIR
	if ! cargo build --quiet --release --manifest-path "$SOURCE_DIR/Cargo.toml" -p mangez-agent; then
		return 1
	fi
	BUILT="$CARGO_TARGET_DIR/release/mangez-agent"
	if [ ! -f "$BUILT" ]; then
		echo "error: cargo build did not produce $BUILT" >&2
		return 1
	fi
	cp "$BUILT" "$TMP_BIN"
}

build_from_source() {
	echo "No prebuilt mangez-agent for $FULL_TARGET v$VERSION; building locally with Rust..." >&2
	if ! command -v cargo >/dev/null 2>&1 || ! command -v git >/dev/null 2>&1; then
		echo "error: no prebuilt agent binary is available and cargo/git were not found." >&2
		echo "Install Rust (https://rustup.rs) and git, or pass --binary PATH." >&2
		return 1
	fi
	SRC_DIR="$WORK_DIR/src"
	if ! GIT_TERMINAL_PROMPT=0 git clone --quiet --depth 1 --branch "v$VERSION" "$REPO_URL" "$SRC_DIR" >/dev/null 2>&1; then
		rm -rf "$SRC_DIR"
		GIT_TERMINAL_PROMPT=0 git clone --quiet --depth 1 "$REPO_URL" "$SRC_DIR"
	fi
	CARGO_TARGET_DIR="$WORK_DIR/cargo-target"
	export CARGO_TARGET_DIR
	cargo build --quiet --release --manifest-path "$SRC_DIR/Cargo.toml" -p mangez-agent
	BUILT="$CARGO_TARGET_DIR/release/mangez-agent"
	if [ ! -f "$BUILT" ]; then
		echo "error: cargo build did not produce $BUILT" >&2
		return 1
	fi
	cp "$BUILT" "$TMP_BIN"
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
	built_from_checkout=0
	if [ -n "$SOURCE_DIR" ] && [ -f "$SOURCE_DIR/Cargo.toml" ]; then
		if build_local_checkout; then
			built_from_checkout=1
		fi
	fi
	if [ "$built_from_checkout" -eq 0 ]; then
		if try_download "$SERVER/api/agent/download/mangez-agent-$FULL_TARGET?version=$VERSION"; then
			echo "Downloaded mangez-agent ${VERSION} (${FULL_TARGET}) from server."
		elif [ -n "$RELEASE_BASE_URL" ] && try_download "${RELEASE_BASE_URL%/}/v${VERSION}/mangez-agent-${FULL_TARGET}"; then
			echo "Downloaded mangez-agent ${VERSION} (${FULL_TARGET}) from release."
		else
			build_from_source
		fi
	fi
fi

chmod 0755 "$TMP_BIN"

if [ "$MODE" = "transient" ] || [ "$MODE" = "transient-root" ]; then
	echo "Starting transient mangez-agent (no config or files are kept)..."
	set -- transient --server "$SERVER" --token "$TOKEN"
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
set -- enroll --server "$SERVER" --token "$TOKEN" --config "$CONFIG_PATH"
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
SOURCE_Q=$(sh_quote "$SOURCE_DIR")
LAUNCHER_TMP="$(mktemp "${TMPDIR:-/tmp}/mangez-agent-launcher.XXXXXX")"
cat >"$LAUNCHER_TMP" <<EOF
#!/bin/sh
# mangez-agent launcher: fetches/builds the server-matching agent on every start (no cache).
set -eu

SERVER_URL=$SERVER_Q
TARGET=$TARGET_Q
CONFIG_PATH=$CONFIG_Q
RELEASE_BASE_URL=$RELEASE_Q
REPO_URL=$REPO_Q
SOURCE_DIR=$SOURCE_Q

if [ "\$#" -eq 0 ]; then
	set -- run --config "\$CONFIG_PATH"
fi

WORK_DIR="\$(mktemp -d "\${TMPDIR:-/tmp}/mangez-agent-run.XXXXXX")"
cleanup() {
	rm -rf "\$WORK_DIR"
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

VERSION="\$(http_text "\$SERVER_URL/api/agent/version/\$TARGET" || true)"
case "\$VERSION" in
	''|*[!0-9A-Za-z._+-]*)
		echo "mangez-agent: could not determine agent version from \$SERVER_URL" >&2
		exit 1
		;;
esac

BIN="\$WORK_DIR/mangez-agent"
if [ -n "\$SOURCE_DIR" ] && [ -f "\$SOURCE_DIR/Cargo.toml" ] && command -v cargo >/dev/null 2>&1 && CARGO_TARGET_DIR="\$WORK_DIR/cargo-target" cargo build --quiet --release --manifest-path "\$SOURCE_DIR/Cargo.toml" -p mangez-agent >/dev/null 2>&1 && [ -f "\$WORK_DIR/cargo-target/release/mangez-agent" ]; then
	cp "\$WORK_DIR/cargo-target/release/mangez-agent" "\$BIN"
elif http_file "\$SERVER_URL/api/agent/download/mangez-agent-\$TARGET?version=\$VERSION" "\$BIN" && [ -s "\$BIN" ]; then
	:
elif rm -f "\$BIN" && [ -n "\$RELEASE_BASE_URL" ] && http_file "\${RELEASE_BASE_URL%/}/v\$VERSION/mangez-agent-\$TARGET" "\$BIN" && [ -s "\$BIN" ]; then
	:
elif rm -f "\$BIN" && command -v cargo >/dev/null 2>&1 && command -v git >/dev/null 2>&1; then
	SRC="\$WORK_DIR/src"
	if GIT_TERMINAL_PROMPT=0 git clone --quiet --depth 1 --branch "v\$VERSION" "\$REPO_URL" "\$SRC" >/dev/null 2>&1 || {
		rm -rf "\$SRC"
		GIT_TERMINAL_PROMPT=0 git clone --quiet --depth 1 "\$REPO_URL" "\$SRC" >/dev/null 2>&1
	}; then
		if CARGO_TARGET_DIR="\$WORK_DIR/cargo-target" cargo build --quiet --release --manifest-path "\$SRC/Cargo.toml" -p mangez-agent >/dev/null 2>&1 && [ -f "\$WORK_DIR/cargo-target/release/mangez-agent" ]; then
			cp "\$WORK_DIR/cargo-target/release/mangez-agent" "\$BIN"
		fi
	fi
fi
if [ ! -s "\$BIN" ]; then
	echo "mangez-agent: failed to obtain agent \$VERSION for \$TARGET" >&2
	exit 1
fi
chmod 0755 "\$BIN"
"\$BIN" "\$@"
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
		PLIST="/Library/LaunchDaemons/com.mangez.agent.plist"
		LOG_FILE="/var/log/mangez-agent.log"
		DOMAIN="system"
		LAUNCH_LABEL="system/com.mangez.agent"
		mkdir -p /Library/LaunchDaemons /var/log
	else
		PLIST="$HOME/Library/LaunchAgents/com.mangez.agent.plist"
		LOG_FILE="$HOME/Library/Logs/mangez-agent.log"
		DOMAIN="gui/$(id -u)"
		LAUNCH_LABEL="gui/$(id -u)/com.mangez.agent"
		mkdir -p "$HOME/Library/LaunchAgents" "$HOME/Library/Logs"
	fi
	cat >"$PLIST" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key>
	<string>com.mangez.agent</string>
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
		if [ "$MODE" = "system" ]; then
			launchctl load -w "$PLIST"
		else
			launchctl load -w "$PLIST"
		fi
	fi
	launchctl kickstart -k "$LAUNCH_LABEL" >/dev/null 2>&1 || true
	if [ "$MODE" = "system" ]; then
		echo "mangez-agent is installed, enrolled, and running under launchd (system daemon)."
	else
		echo "mangez-agent is installed, enrolled, and running under launchd (user agent)."
	fi
	echo "Logs: tail -f $LOG_FILE"
elif [ "$MODE" = "user" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user show-environment >/dev/null 2>&1; then
	UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
	mkdir -p "$UNIT_DIR"
	cat >"$UNIT_DIR/mangez-agent.service" <<EOF
[Unit]
Description=mangez host agent (user)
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
	systemctl --user enable mangez-agent.service >/dev/null 2>&1 || true
	systemctl --user restart mangez-agent.service
	echo "mangez-agent is installed, enrolled, and running as a user systemd service."
	echo "Tip: enable lingering to start at boot without a login session: sudo loginctl enable-linger $(id -un)"
	echo "Logs: journalctl --user -u mangez-agent -f"
elif [ "$MODE" = "system" ] && command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
	cat >/etc/systemd/system/mangez-agent.service <<EOF
[Unit]
Description=mangez host agent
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
	systemctl enable mangez-agent.service >/dev/null 2>&1 || true
	systemctl restart mangez-agent.service
	echo "mangez-agent is installed, enrolled, and running under systemd (system service)."
	echo "Logs: journalctl -u mangez-agent -f"
else
	echo "mangez-agent is installed and enrolled."
	echo "A suitable service manager was not detected. Start it manually:"
	echo "  \"$BIN_PATH\" run --config \"$CONFIG_PATH\""
fi
