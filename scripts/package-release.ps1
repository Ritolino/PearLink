param(
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    $cargoToml = Get-Content "Cargo.toml" -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $version = $Matches[1]
    } else {
        throw "Unable to read version from Cargo.toml"
    }

    $exe = "target\release\pearlink.exe"
    if (-not (Test-Path $exe)) {
        throw "Release executable not found at $exe. Run 'cargo build --release' first."
    }

    $pkgName = "PearLink-v$version-win-x64"
    $stageDir = Join-Path $OutDir $pkgName
    if (Test-Path $stageDir) { Remove-Item $stageDir -Recurse -Force }
    New-Item -ItemType Directory -Path $stageDir -Force | Out-Null

    Copy-Item $exe (Join-Path $stageDir "pearlink.exe")
    foreach ($doc in @("README.md", "README.it.md", "LICENSE-MIT", "LICENSE-APACHE")) {
        if (Test-Path $doc) {
            Copy-Item $doc (Join-Path $stageDir $doc)
        }
    }

    $zipPath = Join-Path $OutDir "$pkgName.zip"
    if (Test-Path $zipPath) { Remove-Item $zipPath -Force }
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -CompressionLevel Optimal
    Remove-Item $stageDir -Recurse -Force

    $exeHash = (Get-FileHash $exe -Algorithm SHA256).Hash.ToLowerInvariant()
    $zipHash = (Get-FileHash $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()

    $sums = @(
        "$zipHash  $pkgName.zip"
        "$exeHash  pearlink.exe"
    )
    Set-Content -Path (Join-Path $OutDir "SHA256SUMS.txt") -Value $sums -Encoding UTF8

    Write-Host "Packaged: $zipPath"
    Write-Host "EXE SHA-256: $exeHash"
    Write-Host "ZIP SHA-256: $zipHash"
} finally {
    Pop-Location
}
