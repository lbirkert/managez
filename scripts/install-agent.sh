#!/bin/sh
# mangez-agent installer.
#
# Usage:
#   curl -fsSL "$SERVER/api/agent/install.sh" | sudo sh -s -- \
#     --server "$SERVER" --token "$ENROLLMENT_TOKEN" --target linux-x86_64 \
#     --mode system [--name "my-box"]
#
# Modes:
#   system      Runs as root; installs a systemd service (Linux) or launchd daemon (macOS).
#   user        Runs without root; installs a user systemd service or launchd agent.
#   foreground  Runs without root or a service; prints the command to start the agent.
set -eu

SERVER=""
TOKEN=""
NAME=""
BINARY=""
BINARY_URL=""
TARGET=""
MODE="system"
VNC_TARGET=""

usage() {
	cat <<'EOF'
Install and enroll the mangez agent.

Options:
  --server URL        Base URL of the mangez server (required)
  --token TOKEN       One-time enrollment token (required)
  --target OS-ARCH    Destination machine target (required: linux-x86_64,
                      linux-aarch64, linux-armv7, macos-aarch64, macos-x86_64)
  --mode MODE         How the agent runs:
                        system      root system service (systemd/launchd), default
                        user        non-root user service (systemd --user/LaunchAgent)
                        foreground  non-root, no service; prints the run command
  --name NAME         Optional friendly name for this machine
  --vnc-target ADDR   Local VNC server address (default: 127.0.0.1:5900)
  --binary PATH       Use a local mangez-agent binary instead of downloading
  --binary-url URL    Download the binary from a custom URL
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
	system|user|foreground) ;;
	*)
		echo "error: invalid --mode: $MODE (expected system, user or foreground)" >&2
		exit 2
		;;
esac

SERVER="${SERVER%/}"

OS_RAW="$(uname -s)"
case "$OS_RAW" in
	Linux) HOST_OS="linux" ;;
	Darwin) HOST_OS="macos" ;;
	*)
		echo "error: unsupported operating system: $OS_RAW" >&2
		exit 1
		;;
esac

case "$TARGET" in
	linux-x86_64|linux-aarch64|linux-armv7|macos-aarch64|macos-x86_64) ;;
	*)
		echo "error: invalid --target: $TARGET" >&2
		echo "expected linux-x86_64, linux-aarch64, linux-armv7, macos-aarch64 or macos-x86_64" >&2
		exit 2
		;;
esac

ARCH_RAW="$(uname -m)"
case "$ARCH_RAW" in
	x86_64|amd64) ARCH="x86_64" ;;
	aarch64|arm64) ARCH="aarch64" ;;
	armv7l|armv7) ARCH="armv7" ;;
	*)
		echo "error: unsupported architecture: $ARCH_RAW" >&2
		exit 1
		;;
esac

TARGET_OS="${TARGET%%-*}"
TARGET_ARCH="${TARGET#*-}"
if [ "$TARGET_OS" != "$HOST_OS" ]; then
	echo "error: target $TARGET does not match this machine's OS ($HOST_OS)" >&2
	exit 1
fi
if [ "$TARGET_ARCH" != "$ARCH" ]; then
	echo "error: target $TARGET does not match this machine's architecture ($ARCH)" >&2
	exit 1
fi

case "$MODE" in
	system)
		if [ "$(id -u)" -ne 0 ]; then
			echo "error: --mode system must run as root (use sudo)" >&2
			exit 1
		fi
		BIN_PATH="/usr/local/bin/mangez-agent"
		CONFIG_PATH="/etc/mangez/agent.json"
		;;
	user|foreground)
		if [ -z "${HOME:-}" ]; then
			echo "error: HOME must be set for --mode $MODE" >&2
			exit 1
		fi
		BIN_PATH="$HOME/.local/bin/mangez-agent"
		CONFIG_PATH="${XDG_CONFIG_HOME:-$HOME/.config}/mangez/agent.json"
		;;
esac

TMP_BIN="$(mktemp "${TMPDIR:-/tmp}/mangez-agent.XXXXXX")"
cleanup() {
	rm -f "$TMP_BIN"
}
trap cleanup EXIT INT TERM

if [ -n "$BINARY" ]; then
	if [ ! -f "$BINARY" ]; then
		echo "error: binary not found: $BINARY" >&2
		exit 1
	fi
	cp "$BINARY" "$TMP_BIN"
else
	if [ -z "$BINARY_URL" ]; then
		BINARY_URL="${SERVER}/api/agent/download/mangez-agent-${TARGET}"
	fi
	echo "Downloading mangez-agent (${TARGET})..."
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "$BINARY_URL" -o "$TMP_BIN"
	elif command -v wget >/dev/null 2>&1; then
		wget -qO "$TMP_BIN" "$BINARY_URL"
	else
		echo "error: curl or wget is required to download the agent" >&2
		exit 1
	fi
fi

chmod 0755 "$TMP_BIN"
mkdir -p "$(dirname "$BIN_PATH")"
if command -v install >/dev/null 2>&1; then
	install -m 0755 "$TMP_BIN" "$BIN_PATH"
else
	cp "$TMP_BIN" "$BIN_PATH"
	chmod 0755 "$BIN_PATH"
fi

echo "Enrolling agent with ${SERVER}..."
set -- enroll --server "$SERVER" --token "$TOKEN" --config "$CONFIG_PATH"
if [ -n "$NAME" ]; then
	set -- "$@" --name "$NAME"
fi
if [ -n "$VNC_TARGET" ]; then
	set -- "$@" --vnc-target "$VNC_TARGET"
fi
"$BIN_PATH" "$@"

if [ "$MODE" = "foreground" ]; then
	echo "mangez-agent is installed and enrolled (foreground mode)."
	echo "Start it with:"
	echo "  \"$BIN_PATH\" run --config \"$CONFIG_PATH\""
	exit 0
fi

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
