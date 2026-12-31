#!/bin/sh
# mangez-server installer for Linux x86_64.
#
# Installs a prebuilt mangez-server binary together with the static web UI
# (served by the server itself, no nginx/Node required), writes a systemd
# service, and provisions a local PostgreSQL database when no DATABASE_URL is
# supplied. The server runs migrations automatically on startup.
set -eu

RELEASE_BASE_URL="${MANGEZ_RELEASE_BASE_URL:-https://github.com/lbirkert/mangez/releases/download}"
ASSET_NAME="mangez-server-linux-x86_64.tar.gz"
SERVICE_NAME="mangez-server"
PREFIX="/opt/mangez"
CONFIG_DIR="/etc/mangez"
VERSION=""
ARCHIVE=""
PUBLIC_URL=""
DATABASE_URL_ARG=""
BIND_ADDR=""
NO_SERVICE=0
NO_POSTGRES=0

usage() {
	cat <<'EOF'
Install or upgrade the mangez server on Linux x86_64.

Usage:
  install-server.sh [options]

Options:
  --version VERSION       Install a specific release (e.g. 0.1.0 or v0.1.0).
                          Defaults to the latest GitHub release.
  --archive PATH          Install from a local mangez-server-linux-x86_64.tar.gz
                          bundle instead of downloading from GitHub.
  --public-url URL        Public URL where users and agents reach the server
                          (default: http://localhost:8080, or keep existing).
  --database-url URL      PostgreSQL connection string. If omitted, the script
                          installs/configures local PostgreSQL when needed, or
                          preserves the existing /etc/mangez/server.env value.
  --bind-addr ADDR        Listen address (default: 0.0.0.0:8080).
  --prefix DIR            Install directory (default: /opt/mangez).
  --config-dir DIR        Config directory (default: /etc/mangez).
  --no-postgres           Never install/configure PostgreSQL; a database URL
                          must be supplied or already present.
  --no-service            Do not create/start a systemd unit (useful for tests
                          or custom process managers).
  -h, --help              Show this help.

Environment:
  MANGEZ_RELEASE_BASE_URL Override the GitHub releases download base URL.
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

read_env_value() {
	[ -f "$ENV_FILE" ] || return 0
	sed -n "s/^$1=//p" "$ENV_FILE" | head -n 1 | tr -d '\r'
}

EXISTING_DATABASE_URL="$(read_env_value DATABASE_URL)"
EXISTING_PUBLIC_URL="$(read_env_value PUBLIC_URL)"
EXISTING_BIND_ADDR="$(read_env_value BIND_ADDR)"

if [ -z "$DATABASE_URL_ARG" ] && [ -n "${DATABASE_URL:-}" ]; then
	DATABASE_URL_ARG="$DATABASE_URL"
fi
DATABASE_URL="${DATABASE_URL_ARG:-$EXISTING_DATABASE_URL}"
PUBLIC_URL="${PUBLIC_URL:-$EXISTING_PUBLIC_URL}"
PUBLIC_URL="${PUBLIC_URL:-http://localhost:8080}"
PUBLIC_URL="${PUBLIC_URL%/}"
BIND_ADDR="${BIND_ADDR:-$EXISTING_BIND_ADDR}"
BIND_ADDR="${BIND_ADDR:-0.0.0.0:8080}"

if [ "$NO_SERVICE" -eq 0 ] && [ "$(id -u)" -ne 0 ]; then
	die "must run as root to install a systemd service (or pass --no-service with a writable --prefix/--config-dir)"
fi

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/mangez-server-install.XXXXXX")"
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
		VERSION="${VERSION#v}"
		URL="${RELEASE_BASE_URL%/}/v${VERSION}/${ASSET_NAME}"
	else
		URL="${RELEASE_BASE_URL%/}/latest/download/${ASSET_NAME}"
	fi
	log "Downloading $URL"
	download_file "$URL" "$PACKAGE_ARCHIVE"
fi

log "Extracting server package"
if tar -tzf "$PACKAGE_ARCHIVE" 2>/dev/null | grep -Eq '(^/|(^|/)\.\.(/|$))'; then
	die "refusing to extract package with unsafe paths"
fi
EXTRACT_DIR="$WORK_DIR/package"
mkdir -p "$EXTRACT_DIR"
tar -xzf "$PACKAGE_ARCHIVE" -C "$EXTRACT_DIR"
if [ ! -f "$EXTRACT_DIR/mangez-server" ] || [ ! -f "$EXTRACT_DIR/web/index.html" ]; then
	die "invalid server package: expected mangez-server and web/index.html"
fi

log "Installing server to $PREFIX"
mkdir -p "$PREFIX"
cp "$EXTRACT_DIR/mangez-server" "$PREFIX/mangez-server"
chmod 0755 "$PREFIX/mangez-server"
rm -rf "$PREFIX/web"
cp -R "$EXTRACT_DIR/web" "$PREFIX/web"
find "$PREFIX/web" -type d -exec chmod 0755 {} +
find "$PREFIX/web" -type f -exec chmod 0644 {} +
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
	HAS_ROLE="$(runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_roles WHERE rolname = 'mangez'" 2>/dev/null | tr -d '[:space:]')"
	if [ "$HAS_ROLE" = "1" ]; then
		runuser -u postgres -- psql -v ON_ERROR_STOP=1 -c "ALTER ROLE mangez WITH LOGIN PASSWORD '$DB_PASS'" >/dev/null
	else
		runuser -u postgres -- psql -v ON_ERROR_STOP=1 -c "CREATE ROLE mangez LOGIN PASSWORD '$DB_PASS'" >/dev/null
	fi
	HAS_DB="$(runuser -u postgres -- psql -tAc "SELECT 1 FROM pg_database WHERE datname = 'mangez'" 2>/dev/null | tr -d '[:space:]')"
	if [ "$HAS_DB" != "1" ]; then
		runuser -u postgres -- createdb -O mangez mangez >/dev/null
	fi
	DATABASE_URL="postgres://mangez:${DB_PASS}@127.0.0.1:5432/mangez"
	log "Provisioned local PostgreSQL database and user 'mangez'"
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
cat > "$ENV_FILE" <<EOF
DATABASE_URL=$DATABASE_URL
BIND_ADDR=$BIND_ADDR
SESSION_TTL_DAYS=14
COOKIE_SECURE=$COOKIE_SECURE
ALLOWED_ORIGINS=$PUBLIC_URL
PUBLIC_URL=$PUBLIC_URL
WEB_DIR=$PREFIX/web
EOF
chmod 0600 "$ENV_FILE"
umask 022

if [ "$NO_SERVICE" -eq 1 ]; then
	log "Installed files without a service."
	echo "Run manually with:"
	echo "  set -a; . '$ENV_FILE'; set +a; '$PREFIX/mangez-server'"
	echo "Then open $PUBLIC_URL"
	exit 0
fi

if ! command -v systemctl >/dev/null 2>&1 || [ ! -d /run/systemd/system ]; then
	log "systemd not available; installed files without a service unit."
	echo "Run manually with:"
	echo "  set -a; . '$ENV_FILE'; set +a; '$PREFIX/mangez-server'"
	exit 0
fi

if ! id -u mangez >/dev/null 2>&1; then
	NOLOGIN="$(command -v nologin || echo /sbin/nologin)"
	useradd --system --home-dir "$PREFIX" --shell "$NOLOGIN" mangez
fi
chown -R root:root "$PREFIX"
chown root:mangez "$ENV_FILE"
chmod 0640 "$ENV_FILE"

UNIT_FILE="/etc/systemd/system/${SERVICE_NAME}.service"
log "Installing systemd unit $UNIT_FILE"
cat > "$UNIT_FILE" <<EOF
[Unit]
Description=mangez server
After=network-online.target postgresql.service
Wants=network-online.target

[Service]
Type=simple
User=mangez
Group=mangez
WorkingDirectory=$PREFIX
EnvironmentFile=$ENV_FILE
ExecStart=$PREFIX/mangez-server
Restart=always
RestartSec=5
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ProtectHome=true

[Install]
WantedBy=multi-user.target
EOF

systemctl daemon-reload
systemctl enable "$SERVICE_NAME" >/dev/null 2>&1 || true
systemctl restart "$SERVICE_NAME"

log "mangez server installed and started"
echo "Open: $PUBLIC_URL"
echo "Logs: journalctl -u $SERVICE_NAME -f"
echo "Config: $ENV_FILE"
