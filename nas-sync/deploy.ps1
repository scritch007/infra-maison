$ErrorActionPreference = "Stop"
$nas = "benjamin@192.168.100.36"
$remote = "/mnt/raid1/docker/nas-sync"

docker build --platform linux/amd64 --tag nas-sync:local $PSScriptRoot
if ($LASTEXITCODE -ne 0) { throw "Local image build or tests failed." }

ssh -o BatchMode=yes -o StrictHostKeyChecking=yes $nas "sudo -n install -d -m u=rwx,go=rx -o benjamin -g benjamin $remote"
if ($LASTEXITCODE -ne 0) { throw "Cannot prepare NAS deployment directory." }

$files = @("compose.yml", "nas-sync.service")
foreach ($file in $files) {
    scp -q -o BatchMode=yes -o StrictHostKeyChecking=yes (Join-Path $PSScriptRoot $file) "${nas}:$remote/$file"
    if ($LASTEXITCODE -ne 0) { throw "Cannot upload $file." }
}

$archive = Join-Path ([IO.Path]::GetTempPath()) ("nas-sync-" + [guid]::NewGuid().ToString("N") + ".tar")
try {
    docker save --output $archive nas-sync:local
    if ($LASTEXITCODE -ne 0) { throw "Cannot export runtime image." }
    scp -q -o BatchMode=yes -o StrictHostKeyChecking=yes $archive "${nas}:$remote/nas-sync-image.tar"
    if ($LASTEXITCODE -ne 0) { throw "Cannot upload runtime image." }
} finally {
    if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive }
}

$script = @'
set -eu
cd /mnt/raid1/docker/nas-sync
docker load --input nas-sync-image.tar
rm -- nas-sync-image.tar
docker compose config --quiet
sudo -n systemd-analyze verify nas-sync.service
sudo -n install -m u=rw,go=r nas-sync.service /etc/systemd/system/nas-sync.service
sudo -n systemctl daemon-reload
sudo -n systemctl enable nas-sync.service
sudo -n systemctl restart nas-sync.service
systemctl is-active --quiet nas-sync.service
curl -q --fail --silent --show-error --max-time 10 http://192.168.100.36:8094/api/job
'@
$encoded = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($script -replace "`r", "") + "`n"))
$encoded | ssh -o BatchMode=yes -o StrictHostKeyChecking=yes $nas "base64 -di | bash -s"
if ($LASTEXITCODE -ne 0) { throw "NAS image import, deployment, or readiness check failed." }
