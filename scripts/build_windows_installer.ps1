$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

try {
    # Extract version from Cargo.toml
    $cargoToml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $AppVersion = $Matches[1]
    } else {
        $AppVersion = '0.1.0'
    }
    Write-Host "Building ShareDash Windows Installer v$AppVersion..." -ForegroundColor Cyan

    # Locate Inno Setup Compiler
    $isccCmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($isccCmd) {
        $IsccExe = $isccCmd.Source
    } elseif (Test-Path "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe") {
        $IsccExe = "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe"
    } elseif (Test-Path "${env:ProgramFiles}\Inno Setup 6\ISCC.exe") {
        $IsccExe = "${env:ProgramFiles}\Inno Setup 6\ISCC.exe"
    } else {
        throw "Inno Setup 6 (ISCC.exe) not found. Install Inno Setup 6 first."
    }

    Write-Host "1/4 Building ShareDash Desktop GUI and CLI release binaries..." -ForegroundColor Yellow
    cargo build --release --features gui --bin sharedash-gui --bin sharedash
    if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed for sharedash-gui / sharedash." }

    Write-Host "2/4 Compiling silent Inno Setup backend with ISCC.exe..." -ForegroundColor Yellow
    New-Item -ItemType Directory -Force -Path (Join-Path $RepoRoot 'target\installer') | Out-Null
    & $IsccExe "/DMyAppVersion=$AppVersion" (Join-Path $RepoRoot 'installer\sharedash.iss')
    if ($LASTEXITCODE -ne 0) { throw "ISCC.exe failed to compile installer\sharedash.iss." }

    $BackendExe = Join-Path $RepoRoot 'target\installer\ShareDash-Backend.exe'
    if (-not (Test-Path $BackendExe)) {
        throw "Expected backend installer not found at $BackendExe"
    }

    Write-Host "3/4 Building ShareDash Setup GPUI installer UI (embedding backend)..." -ForegroundColor Yellow
    cargo build --release --features setup --bin sharedash-setup
    if ($LASTEXITCODE -ne 0) { throw "Cargo release build failed for sharedash-setup." }

    Write-Host "4/4 Packaging ShareDash-Setup.exe..." -ForegroundColor Yellow
    $DistDir = Join-Path $RepoRoot 'dist'
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    $SetupOut = Join-Path $DistDir 'ShareDash-Setup.exe'
    Copy-Item -Force (Join-Path $RepoRoot 'target\release\sharedash-setup.exe') $SetupOut

    $Hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $SetupOut).Hash.ToLowerInvariant()
    "$Hash  ShareDash-Setup.exe" | Set-Content -Encoding ASCII (Join-Path $DistDir 'ShareDash-Setup.exe.sha256')

    $SizeMB = [Math]::Round((Get-Item $SetupOut).Length / 1MB, 2)
    Write-Host ""
    Write-Host "Build succeeded!" -ForegroundColor Green
    Write-Host "  Installer : $SetupOut ($SizeMB MB)"
    Write-Host "  SHA-256   : $Hash"
} finally {
    Pop-Location
}
