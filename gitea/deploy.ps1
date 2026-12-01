# Deploys Gitea and bootstraps a single administrator on the NAS.
$ErrorActionPreference = "Stop"
$nas = "benjamin@192.168.100.36"
$remote = "/mnt/raid1/docker/gitea"

ssh -o BatchMode=yes -o StrictHostKeyChecking=yes $nas "sudo -n install -d -m u=rwx,go= -o benjamin -g benjamin $remote /mnt/raid1/gitea"
if ($LASTEXITCODE -ne 0) { throw "Cannot prepare $remote." }

foreach ($file in @("compose.yml", "gitea.service")) {
    scp -q -o BatchMode=yes -o StrictHostKeyChecking=yes (Join-Path $PSScriptRoot $file) "${nas}:$remote/$file"
    if ($LASTEXITCODE -ne 0) { throw "Cannot upload $file." }
}

$script = @'
set -eu
umask 077
cd /mnt/raid1/docker/gitea

if ! test -f .admin-created && ! test -f admin.env; then
  cat > admin.env <<EOF
GITEA_ADMIN_USERNAME=benjamin
GITEA_ADMIN_EMAIL=admin@git.skritchz.fr
GITEA_ADMIN_PASSWORD=$(openssl rand -hex 24)
EOF
  chmod 600 admin.env
fi

docker compose config --quiet
docker compose pull
sudo -n systemd-analyze verify gitea.service
sudo -n install -m 0644 gitea.service /etc/systemd/system/gitea.service
sudo -n systemctl daemon-reload
sudo -n systemctl enable gitea.service
sudo -n systemctl restart gitea.service

if ! test -f .admin-created; then
  . ./admin.env
  test -n "$GITEA_ADMIN_USERNAME"
  test -n "$GITEA_ADMIN_EMAIL"
  test -n "$GITEA_ADMIN_PASSWORD"
  docker compose exec -T -u git gitea /usr/local/bin/gitea admin user create \
    --config /data/gitea/conf/app.ini \
    --username "$GITEA_ADMIN_USERNAME" \
    --password "$GITEA_ADMIN_PASSWORD" \
    --email "$GITEA_ADMIN_EMAIL" \
    --admin
  touch .admin-created
  chmod 600 .admin-created
fi

systemctl is-active --quiet gitea.service
curl --fail --silent --show-error --max-time 10 \
  http://192.168.100.36:3000/api/healthz
docker compose ps
'@
$encoded = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($script -replace "`r", "") + "`n"))
$encoded | ssh -o BatchMode=yes -o StrictHostKeyChecking=yes $nas "base64 -di | bash -s"
if ($LASTEXITCODE -ne 0) { throw "Gitea deployment or readiness check failed." }
