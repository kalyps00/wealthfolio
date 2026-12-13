#!/usr/bin/env bash
# [CUSTOM] Safe backup script for Wealthfolio SQLite/SQLCipher data on Raspberry Pi 5.
#
# Default mode (`stop-copy`):
#   Briefly stops the Wealthfolio container (~1-2s), archives the entire host data
#   directory (including SQLite/SQLCipher DB, WAL/SHM flushed cleanly, profiles, and
#   encrypted secrets), verifies the archive, writes a SHA-256 checksum, restarts the
#   container (always via trap), and prunes old backups.
#
# Optional mode (`online`):
#   Uses `sqlite3 .backup` without stopping the container. Only works for UNENCRYPTED
#   databases (SQLCipher databases require `stop-copy`).
#
# Environment overrides:
#   REPO_DIR       Path to Wealthfolio repo (default: /srv/wealthfolio/app)
#   ENV_FILE       Path to .env.rpi (default: ${REPO_DIR}/.env.rpi)
#   DATA_DIR       Host /data directory (default: /srv/wealthfolio/data)
#   BACKUP_DIR     Backup destination directory (default: /srv/wealthfolio/backups)
#   KEEP_COUNT     Number of recent backups to retain (default: 14)
#   BACKUP_MODE    "stop-copy" (default) or "online"

set -euo pipefail
umask 077

REPO_DIR="${REPO_DIR:-/srv/wealthfolio/app}"
ENV_FILE="${ENV_FILE:-${REPO_DIR}/.env.rpi}"
DATA_DIR="${DATA_DIR:-/srv/wealthfolio/data}"
BACKUP_DIR="${BACKUP_DIR:-/srv/wealthfolio/backups}"
KEEP_COUNT="${KEEP_COUNT:-14}"
BACKUP_MODE="${BACKUP_MODE:-stop-copy}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --mode)
      BACKUP_MODE="${2:?--mode requires stop-copy or online}"
      shift 2
      ;;
    --keep)
      KEEP_COUNT="${2:?--keep requires a positive integer}"
      shift 2
      ;;
    --data-dir)
      DATA_DIR="${2:?--data-dir requires a path}"
      shift 2
      ;;
    --backup-dir)
      BACKUP_DIR="${2:?--backup-dir requires a path}"
      shift 2
      ;;
    -h|--help)
      sed -n '2,23p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [[ ! -d "$DATA_DIR" ]]; then
  echo "ERROR: DATA_DIR does not exist: $DATA_DIR" >&2
  exit 1
fi

if ! [[ "$KEEP_COUNT" =~ ^[1-9][0-9]*$ ]]; then
  echo "ERROR: KEEP_COUNT must be a positive integer, got: $KEEP_COUNT" >&2
  exit 1
fi

mkdir -p "$BACKUP_DIR"
chmod 700 "$BACKUP_DIR"

TIMESTAMP="$(date -u +%Y%m%d-%H%M%S)"
ARCHIVE="${BACKUP_DIR}/wealthfolio-backup-${TIMESTAMP}.tar.gz"
TMP_ARCHIVE="${ARCHIVE}.tmp"

compose_cmd() {
  docker compose \
    --project-directory "$REPO_DIR" \
    --env-file "$ENV_FILE" \
    -f "${REPO_DIR}/compose.yml" \
    -f "${REPO_DIR}/compose.rpi.yml" \
    "$@"
}

cleanup_tmp() {
  rm -f "$TMP_ARCHIVE"
}

if [[ "$BACKUP_MODE" == "stop-copy" ]]; then
  CONTAINER_WAS_RUNNING=0
  if [[ -f "$ENV_FILE" ]] && compose_cmd ps --status running --services 2>/dev/null | grep -qx "wealthfolio"; then
    CONTAINER_WAS_RUNNING=1
  fi

  restart_if_needed() {
    cleanup_tmp
    if [[ "$CONTAINER_WAS_RUNNING" -eq 1 ]]; then
      echo "[backup] Starting wealthfolio container..."
      compose_cmd start wealthfolio >/dev/null
    fi
  }
  trap restart_if_needed EXIT

  if [[ "$CONTAINER_WAS_RUNNING" -eq 1 ]]; then
    echo "[backup] Stopping wealthfolio container for atomic snapshot..."
    compose_cmd stop wealthfolio >/dev/null
  else
    echo "[backup] Container not running; archiving DATA_DIR directly."
  fi

  tar -czf "$TMP_ARCHIVE" -C "$DATA_DIR" .
  tar -tzf "$TMP_ARCHIVE" >/dev/null
  mv "$TMP_ARCHIVE" "$ARCHIVE"
  chmod 600 "$ARCHIVE"
  sha256sum "$ARCHIVE" > "${ARCHIVE}.sha256"
  chmod 600 "${ARCHIVE}.sha256"

  # Explicitly restart before retention pruning so downtime is minimal.
  if [[ "$CONTAINER_WAS_RUNNING" -eq 1 ]]; then
    echo "[backup] Starting wealthfolio container..."
    compose_cmd start wealthfolio >/dev/null
    CONTAINER_WAS_RUNNING=0
  fi

elif [[ "$BACKUP_MODE" == "online" ]]; then
  if ! command -v sqlite3 >/dev/null 2>&1; then
    echo "ERROR: sqlite3 CLI is required for --mode online." >&2
    exit 1
  fi

  DB_FILE="${DATA_DIR}/wealthfolio.db"
  if [[ ! -f "$DB_FILE" ]]; then
    echo "ERROR: Database file not found: $DB_FILE" >&2
    exit 1
  fi

  # Detect SQLCipher header (standard SQLite starts with "SQLite format 3\0").
  HEADER="$(head -c 15 "$DB_FILE" 2>/dev/null || true)"
  if [[ "$HEADER" != "SQLite format 3" ]]; then
    echo "ERROR: $DB_FILE appears to be encrypted (SQLCipher). Use --mode stop-copy instead." >&2
    exit 1
  fi

  STAGE_DIR="$(mktemp -d)"
  cleanup_online() {
    rm -rf "$STAGE_DIR"
    cleanup_tmp
  }
  trap cleanup_online EXIT

  sqlite3 "$DB_FILE" ".timeout 5000" ".backup '${STAGE_DIR}/wealthfolio.db'"
  sqlite3 "${STAGE_DIR}/wealthfolio.db" "PRAGMA integrity_check;" | grep -qx "ok"

  # Copy non-DB companion files (e.g. encrypted secrets store) without copying active WAL/SHM.
  for item in "$DATA_DIR"/*; do
    base="$(basename "$item")"
    case "$base" in
      wealthfolio.db|wealthfolio.db-wal|wealthfolio.db-shm) continue ;;
    esac
    if [[ -e "$item" ]]; then
      cp -a "$item" "${STAGE_DIR}/${base}"
    fi
  done

  tar -czf "$TMP_ARCHIVE" -C "$STAGE_DIR" .
  tar -tzf "$TMP_ARCHIVE" >/dev/null
  mv "$TMP_ARCHIVE" "$ARCHIVE"
  chmod 600 "$ARCHIVE"
  sha256sum "$ARCHIVE" > "${ARCHIVE}.sha256"
  chmod 600 "${ARCHIVE}.sha256"
else
  echo "ERROR: Invalid BACKUP_MODE '$BACKUP_MODE' (expected 'stop-copy' or 'online')." >&2
  exit 2
fi

echo "[backup] Created: ${ARCHIVE}"

# Prune backups older than the latest KEEP_COUNT archives.
mapfile -t ARCHIVES < <(ls -1t "${BACKUP_DIR}"/wealthfolio-backup-*.tar.gz 2>/dev/null || true)
if (( ${#ARCHIVES[@]} > KEEP_COUNT )); then
  for old in "${ARCHIVES[@]:KEEP_COUNT}"; do
    rm -f "$old" "${old}.sha256"
    echo "[backup] Pruned: ${old}"
  done
fi

echo "[backup] Done (retained up to ${KEEP_COUNT} backups in ${BACKUP_DIR})."
