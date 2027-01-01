#!/bin/sh
# managez-server installer for Linux x86_64.
#
# Installs a prebuilt managez-server binary together with the static web UI
# (served by the server itself, no nginx/Node required), writes a systemd
# service, and provisions a local PostgreSQL database when no DATABASE_URL is
# supplied. The server runs migrations automatically on startup.
set -eu
# Keep running if the invoking SSH session disappears mid-install.
trap '' HUP

RELEASE_BASE_URL="${MANAGEZ_RELEASE_BASE_URL:-https://github.com/lbirkert/managez/releases/download}"
ASSET_NAME="managez-server-linux-x86_64.tar.gz"
SERVICE_NAME="managez-server"
PREFIX="/opt/managez"
CONFIG_DIR="/etc/managez"
VERSION=""
ARCHIVE=""
PUBLIC_URL=""
PUBLIC_URL_CLI=0
DATABASE_URL_ARG=""
BIND_ADDR=""
NO_SERVICE=0
NO_POSTGRES=0
UPDATE=0

usage() {
	cat <<'EOF'
Install or upgrade the managez server on Linux x86_64.

Usage:
  install-server.sh [options]

Options:
  --version VERSION       Install a specific release (e.g. 0.1.0, v0.1.0 or
                          main-nightly). Defaults to the latest GitHub release.
  --archive PATH          Install from a local managez-server-linux-x86_64.tar.gz
                          bundle instead of downloading from GitHub.
  --public-url URL        Public URL where users and agents reach the server
                          (default: http://localhost:8080, or keep existing).
  --database-url URL      PostgreSQL connection string. If omitted, the script
                          installs/configures local PostgreSQL when needed, or
                          preserves the existing /etc/managez/server.env value.
  --bind-addr ADDR        Listen address (default: 0.0.0.0:8080).
  --prefix DIR            Install directory (default: /opt/managez).
  --config-dir DIR        Config directory (default: /etc/managez).
  --no-postgres           Never install/configure PostgreSQL; a database URL
                          must be supplied or already present.
  --no-service            Do not create/start a systemd unit (useful for tests
                          or custom process managers).
  --update                Update an existing installation in place. Preserves
                          the existing configuration (including custom env
                          vars) while replacing the binary and web assets.
  -h, --help              Show this help.

Environment:
  MANAGEZ_RELEASE_BASE_URL Override the GitHub releases download base URL.
EOF
}

die() {
	echo "error: $*" >&2
	exit 1
}

log() {
	echo "==> $*"
}

need_value() {
	[ "$#" -ge 2 ] || die "option $1 requires a value"
}

while [ "$#" -gt 0 ]; do
	case "$1" in
	--version)
		need_value "$@"
		VERSION="$2"
		shift 2
		;;
	--archive)
		need_value "$@"
		ARCHIVE="$2"
		shift 2
		;;
	--public-url)
		need_value "$@"
		PUBLIC_URL="$2"
		PUBLIC_URL_CLI=1
		shift 2
		;;
	--database-url)
		need_value "$@"
		DATABASE_URL_ARG="$2"
		shift 2
		;;
	--bind-addr)
		need_value "$@"
		BIND_ADDR="$2"
		shift 2
		;;
	--prefix)
		need_value "$@"
		PREFIX="$2"
		shift 2
		;;
	--config-dir)
		need_value "$@"
		CONFIG_DIR="$2"
		shift 2
		;;
	--no-postgres)
		NO_POSTGRES=1
		shift
		;;
	--no-service)
		NO_SERVICE=1
		shift
		;;
	--update)
		UPDATE=1
		shift
		;;
	-h | --help)
		usage
		exit 0
		;;
	*)
		die "unknown option: $1 (try --help)"
		;;
	esac
done

OS="$(uname -s)"
ARCH="$(uname -m)"
if [ "$OS" != "Linux" ] || [ "$ARCH" != "x86_64" ]; then
	die "this installer currently supports Linux x86_64 only (detected $OS $ARCH)"
fi

ENV_FILE="$CONFIG_DIR/server.env"
UNIT_FILE="/etc/systemd/system/${SERVICE_NAME}.service"

read_env_value() {
	[ -f "$ENV_FILE" ] || return 0
	sed -n "s/^$1=//p" "$ENV_FILE" | head -n 1 | tr -d '\r'
}

EXISTING_DATABASE_URL="$(read_env_value DATABASE_URL)"
EXISTING_PUBLIC_URL="$(read_env_value PUBLIC_URL)"
EXISTING_BIND_ADDR="$(read_env_value BIND_ADDR)"
EXISTING_COOKIE_SECURE="$(read_env_value COOKIE_SECURE)"
EXISTING_ALLOWED_ORIGINS="$(read_env_value ALLOWED_ORIGINS)"
EXISTING_SESSION_TTL="$(read_env_value SESSION_TTL_DAYS)"
ENV_EXISTS=0
[ -f "$ENV_FILE" ] && ENV_EXISTS=1
INSTALL_EXISTS=0
if [ -x "$PREFIX/managez-server" ] || [ "$ENV_EXISTS" -eq 1 ] || [ -f "$UNIT_FILE" ]; then
	INSTALL_EXISTS=1
fi
if [ "$UPDATE" -eq 1 ] && [ "$INSTALL_EXISTS" -eq 0 ]; then
	die "--update requires an existing installation in $PREFIX (or pass without --update for a fresh install)"
fi

if [ -z "$DATABASE_URL_ARG" ] && [ -n "${DATABASE_URL:-}" ]; then
	DATABASE_URL_ARG="$DATABASE_URL"
fi
DATABASE_URL="${DATABASE_URL_ARG:-$EXISTING_DATABASE_URL}"
if [ "$UPDATE" -eq 1 ] && [ "$PUBLIC_URL_CLI" -eq 0 ] && [ -n "$EXISTING_PUBLIC_URL" ]; then
	PUBLIC_URL="$EXISTING_PUBLIC_URL"
else
	PUBLIC_URL="${PUBLIC_URL:-$EXISTING_PUBLIC_URL}"
	PUBLIC_URL="${PUBLIC_URL:-http://localhost:8080}"
fi
PUBLIC_URL="${PUBLIC_URL%/}"
BIND_ADDR="${BIND_ADDR:-$EXISTING_BIND_ADDR}"
BIND_ADDR="${BIND_ADDR:-0.0.0.0:8080}"

if [ "$NO_SERVICE" -eq 0 ] && [ "$(id -u)" -ne 0 ]; then
	die "must run as root to install a systemd service (or pass --no-service with a writable --prefix/--config-dir)"
fi

# Run the actual installation in a transient systemd unit so a dropped SSH
# connection cannot cancel it halfway through. The caller waits for the unit
# (when still connected) and gets its log; set MANAGEZ_INSTALL_FOREGROUND=1 to
# skip detaching for debugging.
if [ "${MANAGEZ_INSTALL_DETACHED:-0}" != "1" ] && [ "${MANAGEZ_INSTALL_FOREGROUND:-0}" != "1" ] && [ "$NO_SERVICE" -eq 0 ] && [ -f "$0" ] && [ -r "$0" ] && command -v systemd-run >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
	SELF_COPY="$(mktemp "${TMPDIR:-/tmp}/managez-install-server.XXXXXX")"
	cp "$0" "$SELF_COPY"
	chmod 0700 "$SELF_COPY"
	INSTALL_UNIT="managez-install-$(date +%s)-$$"
	INSTALL_LOG="/var/log/managez-install.log"
	if ! : > "$INSTALL_LOG" 2>/dev/null; then
		INSTALL_LOG="$(dirname "$SELF_COPY")/managez-install.$$.log"
		: > "$INSTALL_LOG"
	fi
	log "Starting detached installation in systemd unit $INSTALL_UNIT"
	log "Installation log: $INSTALL_LOG"
	set +e
	systemd-run --quiet --collect --wait --unit="$INSTALL_UNIT" \
		--description="managez server installation" \
		--property="StandardOutput=append:$INSTALL_LOG" \
		--property="StandardError=append:$INSTALL_LOG" \
		--setenv="MANAGEZ_INSTALL_DETACHED=1" \
		/bin/sh "$SELF_COPY" "$@"
	status=$?
	set -e
	rm -f "$SELF_COPY"
	if [ -f "$INSTALL_LOG" ]; then
		cat "$INSTALL_LOG"
	fi
	exit "$status"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/managez-server-install.XXXXXX")"
cleanup() {
	rm -rf "$WORK_DIR"
}
trap cleanup EXIT INT TERM

download_file() {
	url="$1"
	dest="$2"
	if command -v curl >/dev/null 2>&1; then
		curl -fsSL "$url" -o "$dest"
	elif command -v wget >/dev/null 2>&1; then
		wget -qO "$dest" "$url"
	else
		die "curl or wget is required to download the server release"
	fi
}

PACKAGE_ARCHIVE="$WORK_DIR/$ASSET_NAME"
if [ -n "$ARCHIVE" ]; then
	[ -f "$ARCHIVE" ] || die "archive not found: $ARCHIVE"
	PACKAGE_ARCHIVE="$ARCHIVE"
else
	if [ -n "$VERSION" ]; then
		case "$VERSION" in
		main-nightly) RELEASE_TAG="main-nightly" ;;
		v*) RELEASE_TAG="$VERSION" ;;
		*) RELEASE_TAG="v$VERSION" ;;
		esac
		URL="${RELEASE_BASE_URL%/}/${RELEASE_TAG}/${ASSET_NAME}"
		log "Downloading $URL"
		download_file "$URL" "$PACKAGE_ARCHIVE"
	else
		case "${RELEASE_BASE_URL%/}" in
		*/releases/download) URL="${RELEASE_BASE_URL%/download}/latest/download/${ASSET_NAME}" ;;
		*) URL="${RELEASE_BASE_URL%/}/latest/download/${ASSET_NAME}" ;;
		esac
		log "Downloading $URL"
		if ! download_file "$URL" "$PACKAGE_ARCHIVE"; then
			URL="${RELEASE_BASE_URL%/}/main-nightly/${ASSET_NAME}"
			log "No stable release found; downloading $URL"
			download_file "$URL" "$PACKAGE_ARCHIVE"
		fi
	fi
fi

log "Extracting server package"
if tar -tzf "$PACKAGE_ARCHIVE" 2>/dev/null | grep -Eq '(^/|(^|/)\.\.(/|$))'; then
	die "refusing to extract package with unsafe paths"
fi
EXTRACT_DIR="$WORK_DIR/package"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$PACKAGE_ARCHIVE" -C "$EXTRACT_DIR"
if [ ! -f "$EXTRACT_DIR/managez-server" ] || [ ! -f "$EXTRACT_DIR/web/index.html" ]; then
	die "invalid server package: expected managez-server and web/index.html"
fi

if [ "$UPDATE" -eq 1 ] && command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
	if systemctl is-active --quiet "$SERVICE_NAME" 2>/dev/null; then
		log "Stopping $SERVICE_NAME before replacing files"
		systemctl stop "$SERVICE_NAME" || true
	fi
fi

if [ "$UPDATE" -eq 1 ]; then
	log "Updating server in $PREFIX"
else
	log "Installing server to $PREFIX"
fi
mkdir -p "$PREFIX"
cp "$EXTRACT_DIR/managez-server" "$PREFIX/managez-server.new"
chmod 0755 "$PREFIX/managez-server.new"
mv -f "$PREFIX/managez-server.new" "$PREFIX/managez-server"
rm -rf "$PREFIX/web.new" "$PREFIX/web.old"
cp -R "$EXTRACT_DIR/web" "$PREFIX/web.new"
find "$PREFIX/web.new" -type d -exec chmod 0755 {} +
find "$PREFIX/web.new" -type f -exec chmod 0644 {} +
if [ -d "$PREFIX/web" ]; then
	mv "$PREFIX/web" "$PREFIX/web.old"
fi
mv "$PREFIX/web.new" "$PREFIX/web"
rm -rf "$PREFIX/web.old"
if [ -f "$EXTRACT_DIR/LICENSE" ]; then
	cp "$EXTRACT_DIR/LICENSE" "$PREFIX/LICENSE"
fi
if [ -f "$EXTRACT_DIR/README.md" ]; then
	cp "$EXTRACT_DIR/README.md" "$PREFIX/README.md"
fi

ensure_postgres() {
	if command -v apt-get >/dev/null 2>&1; then
		if ! command -v pg_isready >/dev/null 2>&1 || ! pg_isready -q >/dev/null 2>&1; then
			log "Installing PostgreSQL via apt-get"
			apt-get update
			DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends postgresql
		fi
		if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
			systemctl enable --now postgresql >/dev/null 2>&1 || systemctl restart postgresql >/dev/null 2>&1 || true
		elif command -v service >/dev/null 2>&1; then
			service postgresql start >/dev/null 2>&1 || true
		fi
	elif command -v dnf >/dev/null 2>&1 || command -v yum >/dev/null 2>&1; then
		PKG_MGR="dnf"
		command -v dnf >/dev/null 2>&1 || PKG_MGR="yum"
		if ! command -v psql >/dev/null 2>&1; then
			log "Installing PostgreSQL via $PKG_MGR"
			"$PKG_MGR" install -y postgresql-server
			if command -v postgresql-setup >/dev/null 2>&1; then
				postgresql-setup --initdb >/dev/null 2>&1 || true
			fi
		fi
		if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
			systemctl enable --now postgresql >/dev/null 2>&1 || true
		fi
	elif command -v pacman >/dev/null 2>&1; then
		if ! command -v psql >/dev/null 2>&1; then
			log "Installing PostgreSQL via pacman"
			pacman -Sy --noconfirm postgresql
		fi
		if command -v systemctl >/dev/null 2>&1 && [ -d /run/systemd/system ]; then
			systemctl enable --now postgresql >/dev/null 2>&1 || true
		fi
	else
		die "unsupported package manager; install PostgreSQL manually and pass --database-url"
	fi

	i=1
	while [ "$i" -le 30 ]; do
		if command -v pg_isready >/dev/null 2>&1 && pg_isready -q >/dev/null 2>&1; then
			break
		fi
		sleep 1
		i=$((i + 1))
	done
	if ! command -v pg_isready >/dev/null 2>&1 || ! pg_isready -q >/dev/null 2>&1; then
		die "PostgreSQL is not accepting connections; start it and rerun with --database-url"
	fi

	command -v runuser >/dev/null 2>&1 || die "runuser is required to configure local PostgreSQL"
	DB_PASS="$(LC_ALL=C tr -dc 'A-Za-z0-9' < /dev/urandom | head -c 32)"
	HAS_ROLE="$(runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_roles WHERE rolname = 'managez'" 2>/dev/null | tr -d '[:space:]')"
	if [ "$HAS_ROLE" = "1" ]; then
		runuser -u postgres -- psql -v ON_ERROR_STOP=1 -c "ALTER ROLE managez WITH LOGIN PASSWORD '$DB_PASS'" >/dev/null
	else
		runuser -u postgres -- psql -v ON_ERROR_STOP=1 -c "CREATE ROLE managez LOGIN PASSWORD '$DB_PASS'" >/dev/null
	fi
	HAS_DB="$(runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'managez'" 2>/dev/null | tr -d '[:space:]')"
	if [ "$HAS_DB" != "1" ]; then
		runuser -u postgres -- createdb -O managez managez >/dev/null
	fi
	DATABASE_URL="postgres://managez:${DB_PASS}@127.0.0.1:5432/managez"
	log "Provisioned local PostgreSQL database and user 'managez'"
}

if [ -z "$DATABASE_URL" ]; then
	if [ "$NO_POSTGRES" -eq 1 ]; then
		die "DATABASE_URL is required when --no-postgres is set"
	fi
	if [ "$(id -u)" -ne 0 ]; then
		die "DATABASE_URL is required when not running as root"
	fi
	ensure_postgres
fi

set_env_key() {
	file="$1"
	key="$2"
	value="$3"
	tmp="$file.tmp.$$"
	KEY="$key" VALUE="$value" awk '
		BEGIN { done = 0 }
		index($0, ENVIRON["KEY"] "=") == 1 {
			if (!done) {
				print ENVIRON["KEY"] "=" ENVIRON["VALUE"]
				done = 1
			}
			next
		}
		{ print }
		END {
			if (!done) print ENVIRON["KEY"] "=" ENVIRON["VALUE"]
		}
	' "$file" > "$tmp"
	cat "$tmp" > "$file"
	rm -f "$tmp"
}

log "Writing configuration to $ENV_FILE"
mkdir -p "$CONFIG_DIR"
if [ -f "$ENV_FILE" ]; then
	cp "$ENV_FILE" "$ENV_FILE.bak.$(date +%s)"
fi
case "$PUBLIC_URL" in
https://*) COOKIE_SECURE=true ;;
*) COOKIE_SECURE=false ;;
esac
umask 077
if [ "$UPDATE" -eq 1 ] && [ "$ENV_EXISTS" -eq 1 ]; then
	NEW_ENV="$WORK_DIR/server.env.new"
	cp "$ENV_FILE" "$NEW_ENV"
	set_env_key "$NEW_ENV" DATABASE_URL "$DATABASE_URL"
	set_env_key "$NEW_ENV" BIND_ADDR "$BIND_ADDR"
	if [ -z "$EXISTING_SESSION_TTL" ]; then
		set_env_key "$NEW_ENV" SESSION_TTL_DAYS 14
	fi
	if [ "$PUBLIC_URL_CLI" -eq 1 ] || [ -z "$EXISTING_COOKIE_SECURE" ]; then
		set_env_key "$NEW_ENV" COOKIE_SECURE "$COOKIE_SECURE"
	fi
	if [ -z "$EXISTING_ALLOWED_ORIGINS" ]; then
		set_env_key "$NEW_ENV" ALLOWED_ORIGINS "$PUBLIC_URL"
	elif [ "$PUBLIC_URL_CLI" -eq 1 ] && [ "$EXISTING_ALLOWED_ORIGINS" = "$EXISTING_PUBLIC_URL" ] && [ "$PUBLIC_URL" != "$EXISTING_PUBLIC_URL" ]; then
		set_env_key "$NEW_ENV" ALLOWED_ORIGINS "$PUBLIC_URL"
	fi
	if [ "$PUBLIC_URL_CLI" -eq 1 ] || [ -z "$EXISTING_PUBLIC_URL" ]; then
		set_env_key "$NEW_ENV" PUBLIC_URL "$PUBLIC_URL"
	fi
	set_env_key "$NEW_ENV" WEB_DIR "$PREFIX/web"
	cat "$NEW_ENV" > "$ENV_FILE"
else
	cat > "$ENV_FILE" <<EOF
DATABASE_URL=$DATABASE_URL
BIND_ADDR=$BIND_ADDR
SESSION_TTL_DAYS=14
COOKIE_SECURE=$COOKIE_SECURE
ALLOWED_ORIGINS=$PUBLIC_URL
PUBLIC_URL=$PUBLIC_URL
WEB_DIR=$PREFIX/web
EOF
fi
chmod 0600 "$ENV_FILE"
umask 022

if [ "$NO_SERVICE" -eq 1 ]; then
	if [ "$UPDATE" -eq 1 ]; then
		log "Updated files without a service."
	else
		log "Installed files without a service."
	fi
	echo "Run manually with:"
	echo "  set -a; . '$ENV_FILE'; set +a; '$PREFIX/managez-server'"
	echo "Then open $PUBLIC_URL"
	exit 0
fi

if ! command -v systemctl >/dev/null 2>&1 || [ ! -d /run/systemd/system ]; then
	log "systemd not available; installed files without a service unit."
	echo "Run manually with:"
	echo "  set -a; . '$ENV_FILE'; set +a; '$PREFIX/managez-server'"
	exit 0
fi

if ! id -u managez >/dev/null 2>&1; then
	NOLOGIN="$(command -v nologin || echo /sbin/nologin)"
	useradd --system --home-dir "$PREFIX" --shell "$NOLOGIN" managez
fi
chown -R root:root "$PREFIX"
chown root:managez "$ENV_FILE"
chmod 0640 "$ENV_FILE"

UPDATE_HELPER="/usr/local/lib/managez-update"
SUDOERS_FILE="/etc/sudoers.d/managez-update"
log "Installing web update helper $UPDATE_HELPER"
mkdir -p "$(dirname "$UPDATE_HELPER")"
cat > "$UPDATE_HELPER" <<EOF
#!/bin/sh
# Triggered by the managez server (as root via sudo) to update itself.
set -eu
TAG="\${1:?usage: managez-update TAG}"
case "\$TAG" in
main-nightly) ;;
v*)
	case "\$TAG" in
	v|*[!0-9A-Za-z._+-]*) echo "invalid update tag: \$TAG" >&2; exit 2 ;;
	esac
	;;
*) echo "invalid update tag: \$TAG" >&2; exit 2 ;;
esac
HELPER="$UPDATE_HELPER"
PREFIX="$PREFIX"
CONFIG_DIR="$CONFIG_DIR"
RELEASE_BASE_URL="${RELEASE_BASE_URL%/}"
if [ "\${2:-}" != "--apply" ]; then
	if ! command -v systemd-run >/dev/null 2>&1; then
		echo "systemd-run is required for self-updates" >&2
		exit 1
	fi
	exec systemd-run --quiet --collect --unit "managez-update-\$(date +%s)" /bin/sh "\$HELPER" "\$TAG" --apply
fi
WORK_DIR=\$(mktemp -d "\${TMPDIR:-/tmp}/managez-update.XXXXXX")
cleanup() { rm -rf "\$WORK_DIR"; }
trap cleanup EXIT INT TERM
SCRIPT="\$WORK_DIR/install-server.sh"
URL="\$RELEASE_BASE_URL/\$TAG/install-server.sh"
echo "==> Downloading \$URL"
if command -v curl >/dev/null 2>&1; then
	curl -fsSL "\$URL" -o "\$SCRIPT"
elif command -v wget >/dev/null 2>&1; then
	wget -qO "\$SCRIPT" "\$URL"
else
	echo "curl or wget is required" >&2
	exit 1
fi
MANAGEZ_INSTALL_DETACHED=1 sh "\$SCRIPT" --update --version "\$TAG" --prefix "\$PREFIX" --config-dir "\$CONFIG_DIR"
EOF
chmod 0755 "$UPDATE_HELPER"
mkdir -p /etc/sudoers.d
cat > "$SUDOERS_FILE" <<EOF
managez ALL=(root) NOPASSWD: $UPDATE_HELPER main-nightly
managez ALL=(root) NOPASSWD: $UPDATE_HELPER v*
EOF
chmod 0440 "$SUDOERS_FILE"
if command -v visudo >/dev/null 2>&1; then
	visudo -cf "$SUDOERS_FILE" >/dev/null || die "invalid sudoers rule in $SUDOERS_FILE"
fi

log "Installing systemd unit $UNIT_FILE"
cat > "$UNIT_FILE" <<EOF
[Unit]
Description=managez server
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
Type=simple
User=managez
Group=managez
WorkingDirectory=$PREFIX
EnvironmentFile=$ENV_FILE
ExecStart=$PREFIX/managez-server
Restart=always
RestartSec=5
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable "$SERVICE_NAME" >/dev/null 2>&1 || true
systemctl restart "$SERVICE_NAME"
if [ "$UPDATE" -eq 1 ]; then
	sleep 1
	if ! systemctl is-active --quiet "$SERVICE_NAME"; then
		die "$SERVICE_NAME failed to start after update; inspect: journalctl -u $SERVICE_NAME -n 100 --no-pager"
	fi
	log "managez server updated and restarted"
else
	log "managez server installed and started"
fi
echo "Open: $PUBLIC_URL"
echo "Logs: journalctl -u $SERVICE_NAME -f"
echo "Config: $ENV_FILE"
