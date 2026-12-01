# Ships the declarative files to the NAS and (re)starts the Kata-backed proxy.
$ErrorActionPreference = "Stop"
$nas = "benjamin@192.168.100.36"
$remote = "/mnt/raid1/docker/caddy-proxy"

$files = @(
    "Dockerfile", "Caddyfile", "internal.caddy", "legacy-hopto.caddy", "sites.caddy",
    "compose.yaml", "resolv.conf", "resolv-internal.conf", "caddy-proxy.service",
    "nas-status/index.html", "nas-status/style.css"
)

ssh -o BatchMode=yes $nas "mkdir -p $remote/nas-status"
if ($LASTEXITCODE -ne 0) { throw "Cannot prepare $remote." }
foreach ($file in $files) {
    scp -q -o BatchMode=yes (Join-Path $PSScriptRoot $file) "${nas}:$remote/$file"
    if ($LASTEXITCODE -ne 0) { throw "Cannot upload $file." }
}

$script = @'
set -eu
cd /mnt/raid1/docker/caddy-proxy
test -f caddy.env || { echo "caddy.env (CF_API_TOKEN) is missing" >&2; exit 1; }
mkdir -p data-internal config-internal logs-internal
docker compose config --quiet
docker compose build
sudo -n install -m 0644 caddy-proxy.service /etc/systemd/system/caddy-proxy.service
sudo -n systemctl daemon-reload
sudo -n systemctl enable caddy-proxy.service
sudo -n systemctl restart caddy-proxy.service
docker compose ps
'@
$encoded = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($script -replace "`r", "") + "`n"))
$encoded | ssh -o BatchMode=yes $nas "base64 -di | bash -s"
if ($LASTEXITCODE -ne 0) { throw "Deployment failed." }
