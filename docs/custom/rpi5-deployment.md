# Raspberry Pi 5 (`linux/arm64`) + Tailscale Deployment Guide

This guide describes deploying the private Polish Wealthfolio fork on a
Raspberry Pi 5 using Docker, the `compose.rpi.yml` overlay, Tailscale Serve
(automatic private HTTPS), and scheduled SQLite/SQLCipher backups.

## Architecture Overview

- **Container:** `wealthfolio-custom:arm64` (`alpine:3.24`, non-root
  `1000:1000`, `read_only: true` rootfs, `64M` `/tmp` tmpfs, `512M` memory
  limit).
- **Network:** Bound strictly to `127.0.0.1:8088` on the Pi. Never exposed on
  LAN or the public internet.
- **Access:** Terminated with HTTPS via **Tailscale Serve**
  (`https://<pi-name>.<tailnet>.ts.net`), plus Wealthfolio's Argon2id password
  login (`WF_AUTH_PASSWORD_HASH`) and optional SQLCipher DB encryption
  (`WF_DB_REQUIRE_ENCRYPTION=1`).
- **Storage:** Host directory `/srv/wealthfolio/data` (owned by `1000:1000`)
  mounted at `/data` inside the container.

## 1. Building the `linux/arm64` Image

### Option A — Build natively on Raspberry Pi 5 (recommended if Pi has >= 4 GB RAM + NVMe/SSD)

```bash
cd /srv/wealthfolio/app
docker build -t wealthfolio-custom:arm64 .
```

### Option B — Cross-compile on your x86_64 laptop and transfer via SSH

```bash
# On the laptop:
docker buildx build \
  --platform linux/arm64 \
  -t wealthfolio-custom:arm64 \
  --output type=docker,dest=/tmp/wealthfolio-arm64.tar \
  .

scp /tmp/wealthfolio-arm64.tar pi@<pi-host>:/tmp/
ssh pi@<pi-host> "docker load -i /tmp/wealthfolio-arm64.tar && rm -f /tmp/wealthfolio-arm64.tar"
rm -f /tmp/wealthfolio-arm64.tar
```

## 2. Configure `.env.rpi` and Data Directory

```bash
sudo mkdir -p /srv/wealthfolio/data /srv/wealthfolio/backups
sudo chown 1000:1000 /srv/wealthfolio/data
sudo chmod 700 /srv/wealthfolio/data /srv/wealthfolio/backups

cp /srv/wealthfolio/app/docs/custom/env.rpi.example /srv/wealthfolio/app/.env.rpi
chmod 600 /srv/wealthfolio/app/.env.rpi
```

Generate secrets and fill `.env.rpi`:

```bash
# 1. Master key (SAVE A COPY IN YOUR PASSWORD MANAGER!)
openssl rand -base64 32

# 2. Argon2id password hash (put inside single quotes in .env.rpi)
printf '%s' 'YOUR_STRONG_PASSWORD' | argon2 "$(openssl rand -hex 8)" -id -e

# 3. Tailscale MagicDNS hostname (for WF_CORS_ALLOW_ORIGINS=https://<hostname>)
tailscale status --json | jq -r '.Self.DNSName | sub("\\.$"; "")'
```

## 3. Start Wealthfolio + Tailscale Serve

```bash
cd /srv/wealthfolio/app
docker compose --env-file .env.rpi -f compose.yml -f compose.rpi.yml up -d

# Verify local health
curl -fsS http://127.0.0.1:8088/api/v1/healthz
curl -fsS http://127.0.0.1:8088/api/v1/custom/health

# Expose privately over Tailscale HTTPS (requires HTTPS enabled in Tailscale Admin Console)
sudo tailscale serve --bg http://127.0.0.1:8088
tailscale serve status
```

## 4. Homepage (`gethomepage/homepage`) Widget Integration

Set `WF_CUSTOM_WIDGET_TOKEN` in `.env.rpi` (generate with
`openssl rand -hex 24`), connect the Homepage container to the external Docker
network `wealthfolio_default`, and add a `customapi` widget in
`/srv/homepage/config/services.yaml`:

```yaml
- Finanse:
    - Wealthfolio:
        href: https://<pi-name>.<tailnet>.ts.net:8443
        description: Portfel, Obligacje Skarbowe (EDO/COI/TOS), PIT-38
        siteMonitor: http://wealthfolio:8088/api/v1/healthz
        widget:
          type: customapi
          url: http://wealthfolio:8088/api/v1/custom/widget
          headers:
            X-Widget-Token: "<WF_CUSTOM_WIDGET_TOKEN>"
          mappings:
            - field: netWorth
              label: Net Worth
              format: number
              suffix: " PLN"
            - field: bondsNetEarlyPln
              label: Obligacje (netto)
              format: number
              suffix: " PLN"
            - field: ikeUsedPct
              label: Limit IKE
              format: percent
            - field: nextMaturityDays
              label: Wykup za (dni)
              format: number
```

## 5. Automated Daily Backups

Test the backup script manually first:

```bash
/srv/wealthfolio/app/scripts/custom/backup-sqlite.sh
```

Schedule daily at 03:30 Warsaw time (via `crontab -e` for the user with Docker
access, or a systemd timer):

```cron
30 3 * * * /srv/wealthfolio/app/scripts/custom/backup-sqlite.sh >> /srv/wealthfolio/backups/backup.log 2>&1
```

> **Tip:** Periodically copy `/srv/wealthfolio/backups/*.tar.gz` off the Pi
> (e.g., via `rsync` to your laptop/NAS) and keep `WF_SECRET_KEY` backed up
> separately in a password manager.

## 6. Restoring from a Backup

```bash
cd /srv/wealthfolio/app
docker compose --env-file .env.rpi -f compose.yml -f compose.rpi.yml stop wealthfolio

# Verify checksum
sha256sum -c /srv/wealthfolio/backups/wealthfolio-backup-YYYYMMDD-HHMMSS.tar.gz.sha256

# Replace data directory contents
sudo rm -rf /srv/wealthfolio/data/*
sudo tar -xzf /srv/wealthfolio/backups/wealthfolio-backup-YYYYMMDD-HHMMSS.tar.gz -C /srv/wealthfolio/data
sudo chown -R 1000:1000 /srv/wealthfolio/data

docker compose --env-file .env.rpi -f compose.yml -f compose.rpi.yml start wealthfolio
```
