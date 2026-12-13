$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$SpikeDir = Join-Path $RepoRoot 'spike'
$ArtifactsDir = Join-Path $RepoRoot 'artifacts'
$ZipName = 'DropLink-spike-0.0.1-win-x64.zip'
$ZipPath = Join-Path $ArtifactsDir $ZipName

$env:Path += ";$env:USERPROFILE\.cargo\bin"

Push-Location $SpikeDir
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release fallito con codice $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

$ExePath = Join-Path $SpikeDir 'target\release\droplink-spike.exe'
$InstrPath = Join-Path $SpikeDir 'ISTRUZIONI.txt'

if (-not (Test-Path $ExePath)) { throw "Eseguibile non trovato: $ExePath" }
if (-not (Test-Path $InstrPath)) { throw "Istruzioni non trovate: $InstrPath" }

New-Item -ItemType Directory -Force -Path $ArtifactsDir | Out-Null
$Staging = Join-Path $ArtifactsDir '_staging_spike'
if (Test-Path $Staging) { Remove-Item -Recurse -Force $Staging }
New-Item -ItemType Directory -Force -Path $Staging | Out-Null

Copy-Item $ExePath (Join-Path $Staging 'droplink-spike.exe')
Copy-Item $InstrPath (Join-Path $Staging 'ISTRUZIONI.txt')

if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path (Join-Path $Staging '*') -DestinationPath $ZipPath -CompressionLevel Optimal
Remove-Item -Recurse -Force $Staging

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash
$ExeMB = [math]::Round((Get-Item $ExePath).Length / 1MB, 2)
$ZipMB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)

Write-Host "Pacchetto creato: $ZipPath ($ZipMB MB, exe $ExeMB MB)"
Write-Host "SHA-256: $Hash"
