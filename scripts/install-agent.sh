#!/bin/sh
# mangez-agent installer.
#
# Usage:
#   curl -fsSL "$SERVER/api/agent/install.sh" | sudo sh -s -- \
#     --server "$SERVER" --token "$ENROLLMENT_TOKEN" [--name "my-box"]
#
# Optional flags:
#   --binary /path/to/mangez-agent   Use an already available local binary
#   --binary-url URL                 Download the binary from a custom URL
set -eu

SERVER=""
TOKEN=""
NAME=""
BINARY=""
BINARY_URL=""

usage() {
	cat <<'EOF'
Install and enroll the mangez agent.

Options:
  --server URL        Base URL of the mangez server (required)
  --token TOKEN       One-time enrollment token (required)
  --name NAME         Optional friendly name for this machine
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

if [ -z "$SERVER" ] || [ -z "$TOKEN" ]; then
	echo "error: --server and --token are required" >&2
	usage >&2
	exit 2
fi

if [ "$(id -u)" -ne 0 ]; then
	echo "error: installer must run as root (use sudo)" >&2
	exit 1
fi

SERVER="${SERVER%/}"

OS_RAW="$(uname -s)"
case "$OS_RAW" in
	Linux) OS="linux" ;;
	Darwin) OS="macos" ;;
	*)
		echo "error: unsupported operating system: $OS_RAW" >&2
		exit 1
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

TARGET="${OS}-${ARCH}"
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
mkdir -p /usr/local/bin
if command -v install >/dev/null 2>&1; then
	install -m 0755 "$TMP_BIN" /usr/local/bin/mangez-agent
else
	cp "$TMP_BIN" /usr/local/bin/mangez-agent
	chmod 0755 /usr/local/bin/mangez-agent
fi

echo "Enrolling agent with ${SERVER}..."
if [ -n "$NAME" ]; then
	/usr/local/bin/mangez-agent enroll --server "$SERVER" --token "$TOKEN" --name "$NAME"
else
	/usr/local/bin/mangez-agent enroll --server "$SERVER" --token "$TOKEN"
fi

if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
	cat >/etc/systemd/system/mangez-agent.service <<'EOF'
[Unit]
Description=mangez host agent
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=/usr/local/bin/mangez-agent run --config /etc/mangez/agent.json
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF
	systemctl daemon-reload
	systemctl enable mangez-agent.service >/dev/null 2>&1 || true
	systemctl restart mangez-agent.service
	echo "mangez-agent is installed, enrolled, and running under systemd."
	echo "Logs: journalctl -u mangez-agent -f"
else
	echo "mangez-agent is installed and enrolled."
	echo "systemd was not detected. Start it manually:"
	echo "  /usr/local/bin/mangez-agent run --config /etc/mangez/agent.json"
fi
