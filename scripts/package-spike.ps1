$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
$SpikeDir = Join-Path $RepoRoot 'spike'
$DesktopDir = [Environment]::GetFolderPath('Desktop')
$FolderName = 'DropLink-spike-0.0.1-win-x64'
$OutFolder = Join-Path $DesktopDir $FolderName
$ZipPath = Join-Path $DesktopDir "$FolderName.zip"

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

New-Item -ItemType Directory -Force -Path $OutFolder | Out-Null
Copy-Item -Force $ExePath (Join-Path $OutFolder 'droplink-spike.exe')
Copy-Item -Force $InstrPath (Join-Path $OutFolder 'ISTRUZIONI.txt')

if (Test-Path $ZipPath) { Remove-Item -Force $ZipPath }
Compress-Archive -Path (Join-Path $OutFolder 'droplink-spike.exe'), (Join-Path $OutFolder 'ISTRUZIONI.txt') -DestinationPath $ZipPath -CompressionLevel Optimal

$Hash = (Get-FileHash -Path $ZipPath -Algorithm SHA256).Hash
$ExeMB = [math]::Round((Get-Item $ExePath).Length / 1MB, 2)
$ZipMB = [math]::Round((Get-Item $ZipPath).Length / 1MB, 2)

Write-Host "Cartella aggiornata: $OutFolder"
Write-Host "Zip creato: $ZipPath ($ZipMB MB, exe $ExeMB MB)"
Write-Host "SHA-256: $Hash"
