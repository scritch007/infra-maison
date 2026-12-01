# Caddy proxies (Kata Containers micro-VMs)

The public DMZ and private LAN reverse proxies are fully described by the files
in this directory:

| File | Role |
| --- | --- |
| `Dockerfile` | Caddy 2.11.9 + `caddy-dns/cloudflare` 0.2.4, config and status page baked in |
| `Caddyfile`, `legacy-hopto.caddy` | Public sites on the DMZ |
| `internal.caddy`, `sites.caddy` | Private sites on the LAN |
| `nas-status/` | Static page served on `status.skritchz.fr` |
| `compose.yaml` | Runtime: public and private Kata VMs, addresses, volumes, healthchecks |
| `resolv.conf`, `resolv-internal.conf` | DNS for each VM (Kata cannot use Docker's embedded resolver) |
| `caddy-proxy.service` | Starts the stack at boot once the RAID is mounted |
| `deploy.ps1` | Copies these files to the NAS and restarts the service |

## How it runs

On the NAS, Docker has an extra runtime `kata` (`/etc/docker/daemon.json`)
backed by Kata Containers 4.4.0 installed under `/opt/kata` (QEMU + its own
guest kernel). `runtime: kata` makes Docker boot the container as a small VM,
so Caddy does not share the NAS kernel.

The public container is attached to `br-dmz` with `192.168.30.10`; it serves
HA, photos, and the legacy public names. It cannot directly join the LAN. The
private container has a fixed address on an isolated Docker bridge and exposes
TCP 443 on the NAS LAN address `192.168.100.36`; it serves every service for
LAN/VPN clients, including HA, photos, and the LAN-only Gitea instance. These
are independent Kata micro-VMs so a compromise of the public proxy does not
grant it a LAN interface.

## State kept outside Git (on the NAS)

`/mnt/raid1/docker/caddy-proxy/`:

- `caddy.env` — `CF_API_TOKEN=...` (benjamin, mode 600)
- `data/`, `config/`, `logs/` — public proxy state
- `data-internal/`, `config-internal/`, `logs-internal/` — private proxy state

The internal proxy uses DNS-01 for every local-only hostname. Caddy temporarily
creates `_acme-challenge` TXT records in Cloudflare, obtains the trusted
certificate, and removes each TXT record. Consequently, a hostname does not
need a public A/AAAA/CNAME record; only the local UniFi DNS record is exposed
to LAN clients.

## Deploy a change

```powershell
.\caddy-proxy\deploy.ps1
```

Useful commands on the NAS:

```bash
cd /mnt/raid1/docker/caddy-proxy
docker compose ps
docker compose logs
sudo tail -f logs/caddy.log
sudo tail -f logs-internal/caddy.log
docker exec caddy-proxy-caddy-public-1 uname -r
docker exec caddy-proxy-caddy-internal-1 uname -r
```

## Rebuild from scratch

1. Install Kata on the NAS and register the runtime (see `Architecture-NAS.md`).
2. Create `/mnt/raid1/docker/caddy-proxy/caddy.env` with the Cloudflare token.
3. Optionally restore `data/` from a backup to keep existing certificates.
4. Run `deploy.ps1`.

After deployment, configure UniFi local DNS:

- All `skritchz.fr` service names used locally, including `ha`, `photos`, and
  `git`, → LAN proxy `192.168.100.36`
- Public Cloudflare names `ha` and `photos` → WAN/DMZ proxy as before
- Do not publish `git` in Cloudflare
