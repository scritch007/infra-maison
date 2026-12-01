# Gitea

Self-hosted Git service for `https://git.skritchz.fr`. Compose and credentials
are under `/mnt/raid1/docker/gitea`; all Gitea data is persisted directly under
`/mnt/raid1/gitea` on the NAS.

## Deployment

From this repository:

```powershell
.\gitea\deploy.ps1
```

The script installs and starts the Compose project, creates a random initial
administrator password when needed, and stores the credentials in
`/mnt/raid1/docker/gitea/admin.env` with mode `600`. Sign in once as `benjamin`
and change that password, then remove `admin.env`. Public registration and the
Gitea installation wizard are disabled.

To read the initial credentials on the NAS:

```bash
sudo cat /mnt/raid1/docker/gitea/admin.env
```

Do not copy `admin.env` into this repository or into a backup with public
access. Once the password has been changed and recorded in your password
manager, remove this bootstrap file.

## Access

- HTTPS (LAN/VPN): `https://git.skritchz.fr`
- Direct LAN health endpoint: `http://192.168.100.36:3000/api/healthz`
- Git over SSH from the LAN: `ssh://git@192.168.100.36:3022/OWNER/REPOSITORY.git`

Git-over-HTTPS is available only through the LAN Caddy proxy. TCP 3022 is
intentionally not forwarded through the internet gateway or the DMZ.

## Network requirements

UniFi local DNS must resolve `git.skritchz.fr` to `192.168.100.36`; the LAN
Caddy proxy then routes it to the NAS on TCP 3000. Cloudflare must not contain
a public A/AAAA/CNAME for `git.skritchz.fr`, and the DMZ does not need access to
Gitea.

The LAN Caddy still obtains a trusted Let's Encrypt certificate through the
DNS-01 challenge. It temporarily creates a Cloudflare `_acme-challenge` TXT
record with the existing restricted API token. Therefore a public address
record is unnecessary; outbound access from the NAS to Cloudflare and
Let's Encrypt is required.

## State and operations

- Repositories and configuration: `/mnt/raid1/gitea`
- SQLite database: `/mnt/raid1/gitea/gitea/gitea.db`
- Administrator credentials: `/mnt/raid1/docker/gitea/admin.env`
- Systemd unit: `gitea.service`

Useful commands:

```bash
sudo systemctl status gitea.service
cd /mnt/raid1/docker/gitea
docker compose ps
docker compose logs --tail 100
```

Back up `/mnt/raid1/gitea` and `admin.env` together after application writes stop or after
using Gitea's dump command. Updating the image requires pulling and restarting
the project; the `1.24` tag remains on the intended minor release line.
