# Caddy proxy (Kata Containers micro-VM)

The DMZ reverse proxy is fully described by the files in this directory:

| File | Role |
| --- | --- |
| `Dockerfile` | Caddy 2.11.9 + `caddy-dns/cloudflare` 0.2.4, config and status page baked in |
| `Caddyfile`, `legacy-hopto.caddy`, `sites.caddy` | Sites and access rules |
| `nas-status/` | Static page served on `status.skritchz.fr` |
| `compose.yaml` | Runtime: Kata VM, DMZ address/MAC, volumes, healthcheck |
| `resolv.conf` | DNS for the VM (Kata cannot use Docker's embedded resolver) |
| `caddy-proxy.service` | Starts the stack at boot once the RAID is mounted |
| `deploy.ps1` | Copies these files to the NAS and restarts the service |

## How it runs

On the NAS, Docker has an extra runtime `kata` (`/etc/docker/daemon.json`)
backed by Kata Containers 4.4.0 installed under `/opt/kata` (QEMU + its own
guest kernel). `runtime: kata` makes Docker boot the container as a small VM,
so Caddy does not share the NAS kernel.

The container is attached to `br-dmz` through a macvlan network with a fixed
IP and MAC, exactly like the former libvirt VM. The NAS itself still has no
address on the DMZ.

## State kept outside Git (on the NAS)

`/mnt/raid1/docker/caddy-proxy/`:

- `caddy.env` — `CF_API_TOKEN=...` (benjamin, mode 600)
- `data/` — certificates and ACME account (root, 700)
- `config/` — Caddy autosave
- `logs/` — `caddy.log`, `access.log`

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
docker exec caddy-proxy-caddy-1 uname -r   # guest kernel, not the NAS one
```

## Rebuild from scratch

1. Install Kata on the NAS and register the runtime (see `Architecture-NAS.md`).
2. Create `/mnt/raid1/docker/caddy-proxy/caddy.env` with the Cloudflare token.
3. Optionally restore `data/` from a backup to keep existing certificates.
4. Run `deploy.ps1`.
