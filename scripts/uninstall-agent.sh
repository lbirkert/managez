#!/bin/sh
# managez-agent uninstaller.
#
# Usage:
#   # Remove a system install (run as root):
#   curl -fsSL "$SERVER/api/agent/uninstall.sh" | sudo sh
#
#   # Remove a user install:
#   curl -fsSL "$SERVER/api/agent/uninstall.sh" | sh
#
# Options:
#   --mode auto|system|user   Which install to remove (default: auto = root -> system, otherwise user)
#   -h, --help                Show this help
set -eu

MODE="auto"

usage() {
	cat <<'EOF'
Stop and remove a managez-agent installation (launcher, config, and service).

Options:
  --mode MODE   Which installation to remove:
                  system  root service (systemd system unit or launchd daemon)
                  user    non-root service install
                  auto    system when run as root, otherwise user (default)
  -h, --help    Show this help

Notes:
  - System installs must be uninstalled with sudo.
  - This does not delete the machine entry on the lbirkert.com/managez server; remove it in the UI.
EOF
}

while [ $# -gt 0 ]; do
	case "$1" in
		--mode)
			[ $# -ge 2 ] || { echo "error: --mode needs a value" >&2; exit 2; }
			MODE="$2"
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

case "$MODE" in
	auto)
		if [ "$(id -u)" -eq 0 ]; then
			MODE="system"
		else
			MODE="user"
		fi
		;;
	system|user) ;;
	*)
		echo "error: invalid --mode: $MODE (expected auto, system or user)" >&2
		exit 2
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
		CACHE_DIR="/var/cache/managez-agent"
		;;
	user)
		if [ -z "${HOME:-}" ]; then
			echo "error: HOME must be set for --mode user" >&2
			exit 1
		fi
		BIN_PATH="$HOME/.local/bin/managez-agent"
		CONFIG_PATH="${XDG_CONFIG_HOME:-$HOME/.config}/managez/agent.json"
		CACHE_DIR="${XDG_CACHE_HOME:-$HOME/.cache}/managez-agent"
		;;
esac

OS_RAW="$(uname -s)"
case "$OS_RAW" in
	Darwin)
		if [ "$MODE" = "system" ]; then
			PLIST="/Library/LaunchDaemons/com.managez.agent.plist"
			DOMAIN="system"
			launchctl bootout "$DOMAIN" "$PLIST" >/dev/null 2>&1 || true
			launchctl bootout "system/com.managez.agent" >/dev/null 2>&1 || true
			launchctl unload "$PLIST" >/dev/null 2>&1 || true
			rm -f "$PLIST"
		else
			PLIST="$HOME/Library/LaunchAgents/com.managez.agent.plist"
			DOMAIN="gui/$(id -u)"
			launchctl bootout "$DOMAIN" "$PLIST" >/dev/null 2>&1 || true
			launchctl bootout "$DOMAIN/com.managez.agent" >/dev/null 2>&1 || true
			launchctl unload "$PLIST" >/dev/null 2>&1 || true
			rm -f "$PLIST"
		fi
		;;
	Linux)
		if [ "$MODE" = "system" ]; then
			if command -v systemctl >/dev/null 2>&1; then
				systemctl disable --now managez-agent.service >/dev/null 2>&1 || true
				systemctl stop managez-agent.service >/dev/null 2>&1 || true
			fi
			rm -f /etc/systemd/system/managez-agent.service
			if command -v systemctl >/dev/null 2>&1; then
				systemctl daemon-reload >/dev/null 2>&1 || true
			fi
		else
			UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
			if command -v systemctl >/dev/null 2>&1; then
				systemctl --user disable --now managez-agent.service >/dev/null 2>&1 || true
				systemctl --user stop managez-agent.service >/dev/null 2>&1 || true
			fi
			rm -f "$UNIT_DIR/managez-agent.service"
			if command -v systemctl >/dev/null 2>&1; then
				systemctl --user daemon-reload >/dev/null 2>&1 || true
			fi
		fi
		;;
	*)
		echo "warning: unsupported operating system: $OS_RAW; removing files only" >&2
		;;
esac

# Stop any process that was started outside the service manager (for example
# a user install in another terminal).
pkill -x managez-agent >/dev/null 2>&1 || true

rm -f "$BIN_PATH"
rm -f "$CONFIG_PATH"
rmdir "$(dirname "$CONFIG_PATH")" >/dev/null 2>&1 || true
rm -rf "$CACHE_DIR"

echo "managez-agent (${MODE} install) removed."
echo "Launcher: $BIN_PATH"
echo "Config: $CONFIG_PATH"
echo "Cache: $CACHE_DIR"
echo "Remove the machine entry in the lbirkert.com/managez UI if it is no longer needed."
