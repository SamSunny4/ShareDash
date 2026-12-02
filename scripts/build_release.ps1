param(
    [switch]$SkipWindows
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

function Write-Sha256File {
    param(
        [Parameter(Mandatory = $true)][string]$FilePath
    )
    $hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $FilePath).Hash.ToLowerInvariant()
    $name = [System.IO.Path]::GetFileName($FilePath)
    "$hash  $name" | Set-Content -Encoding ASCII "$FilePath.sha256"
    return $hash
}

function Test-CompatibleJavaHome {
    param([string]$Candidate)
    if (-not $Candidate -or -not (Test-Path (Join-Path $Candidate 'bin\java.exe'))) {
        return $false
    }
    $releaseFile = Join-Path $Candidate 'release'
    if (Test-Path $releaseFile) {
        $rel = Get-Content $releaseFile -Raw
        if ($rel -match 'JAVA_VERSION="(17|21)\.') {
            return $true
        }
        return $false
    }
    $prevErr = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        $verOut = cmd /c "`"$Candidate\bin\java.exe`" -version 2>&1" | Out-String
        return ($verOut -match 'version "(17|21)\.')
    } finally {
        $ErrorActionPreference = $prevErr
    }
}

function Find-CompatibleJavaHome {
    if (Test-CompatibleJavaHome $env:JAVA_HOME) {
        return $env:JAVA_HOME
    }
    $candidates = @(
        "$env:ProgramFiles\Android\Android Studio\jbr",
        "$env:ProgramFiles\Eclipse Adoptium\jdk-21*",
        "$env:ProgramFiles\Eclipse Adoptium\jdk-17*",
        "$env:ProgramFiles\Java\jdk-21*",
        "$env:ProgramFiles\Java\jdk-17*"
    )
    foreach ($pattern in $candidates) {
        foreach ($dir in (Get-Item $pattern -ErrorAction SilentlyContinue)) {
            if (Test-CompatibleJavaHome $dir.FullName) {
                return $dir.FullName
            }
        }
    }
    return $null
}

try {
    $cargoToml = Get-Content (Join-Path $RepoRoot 'Cargo.toml') -Raw
    if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') {
        $AppVersion = $Matches[1]
    } else {
        $AppVersion = '0.1.0'
    }

    $ReleaseDir = Join-Path $RepoRoot 'dist\release'
    New-Item -ItemType Directory -Force -Path $ReleaseDir | Out-Null

    Write-Host "=== Building ShareDash Release v$AppVersion ===" -ForegroundColor Cyan

    if (-not $SkipWindows) {
        # 1. Setup Installer (also builds release sharedash-gui.exe + sharedash.exe)
        Write-Host "[1/4] Building Windows Setup Installer (ShareDash-Setup.exe)..." -ForegroundColor Yellow
        & (Join-Path $PSScriptRoot 'build_windows_installer.ps1')
        if ($LASTEXITCODE -ne 0) { throw "build_windows_installer.ps1 failed." }
    } else {
        Write-Host "[1/4] Reusing existing Windows Setup Installer & binaries (-SkipWindows)..." -ForegroundColor Yellow
    }

    $SetupSrc = Join-Path $RepoRoot 'dist\ShareDash-Setup.exe'
    $SetupDst = Join-Path $ReleaseDir 'ShareDash-Setup.exe'
    Copy-Item -Force $SetupSrc $SetupDst
    $SetupHash = Write-Sha256File -FilePath $SetupDst

    # 2. Portable GUI ZIP
    Write-Host "[2/4] Packaging Portable GUI (ShareDash-Portable-GUI-windows-x86_64.zip)..." -ForegroundColor Yellow
    $StageGui = Join-Path $RepoRoot 'target\release-stage\portable-gui'
    if (Test-Path $StageGui) { Remove-Item -Recurse -Force $StageGui }
    New-Item -ItemType Directory -Force -Path $StageGui | Out-Null
    Copy-Item (Join-Path $RepoRoot 'target\release\sharedash-gui.exe') $StageGui
    Copy-Item (Join-Path $RepoRoot 'README.md') $StageGui
    Copy-Item (Join-Path $RepoRoot 'DESKTOP_GUIDE.md') $StageGui
    Copy-Item (Join-Path $RepoRoot 'LICENSE') $StageGui
    $GuiZip = Join-Path $ReleaseDir 'ShareDash-Portable-GUI-windows-x86_64.zip'
    Compress-Archive -Path "$StageGui\*" -DestinationPath $GuiZip -Force
    $GuiHash = Write-Sha256File -FilePath $GuiZip

    # 3. Portable CLI ZIP
    Write-Host "[3/4] Packaging Portable CLI (ShareDash-Portable-CLI-windows-x86_64.zip)..." -ForegroundColor Yellow
    $StageCli = Join-Path $RepoRoot 'target\release-stage\portable-cli'
    if (Test-Path $StageCli) { Remove-Item -Recurse -Force $StageCli }
    New-Item -ItemType Directory -Force -Path $StageCli | Out-Null
    Copy-Item (Join-Path $RepoRoot 'target\release\sharedash.exe') $StageCli
    Copy-Item (Join-Path $RepoRoot 'README.md') $StageCli
    Copy-Item (Join-Path $RepoRoot 'LICENSE') $StageCli
    $CliZip = Join-Path $ReleaseDir 'ShareDash-Portable-CLI-windows-x86_64.zip'
    Compress-Archive -Path "$StageCli\*" -DestinationPath $CliZip -Force
    $CliHash = Write-Sha256File -FilePath $CliZip

    # 4. Android APK
    Write-Host "[4/4] Building Android APK (ShareDash.apk)..." -ForegroundColor Yellow
    $JavaHome = Find-CompatibleJavaHome
    $PrevJavaHome = $env:JAVA_HOME
    if ($JavaHome) {
        Write-Host "  Using JAVA_HOME=$JavaHome" -ForegroundColor DarkGray
        $env:JAVA_HOME = $JavaHome
    }
    Push-Location (Join-Path $RepoRoot 'android')
    $prevErr = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & .\gradlew.bat assembleDebug --no-daemon
        $gradleExit = $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prevErr
        Pop-Location
        $env:JAVA_HOME = $PrevJavaHome
    }
    if ($gradleExit -ne 0) { throw "Gradle assembleDebug failed with exit code $gradleExit." }

    $ApkSrc = Join-Path $RepoRoot 'android\app\build\outputs\apk\debug\app-debug.apk'
    if (-not (Test-Path $ApkSrc)) {
        throw "APK output not found at $ApkSrc"
    }
    $ApkDst = Join-Path $ReleaseDir 'ShareDash.apk'
    Copy-Item -Force $ApkSrc $ApkDst
    Copy-Item -Force $ApkSrc (Join-Path $RepoRoot 'dist\ShareDash.apk')
    $ApkHash = Write-Sha256File -FilePath $ApkDst
    Write-Sha256File -FilePath (Join-Path $RepoRoot 'dist\ShareDash.apk') | Out-Null

    # Combined SHA256SUMS.txt
    @(
        "$SetupHash  ShareDash-Setup.exe"
        "$GuiHash  ShareDash-Portable-GUI-windows-x86_64.zip"
        "$CliHash  ShareDash-Portable-CLI-windows-x86_64.zip"
        "$ApkHash  ShareDash.apk"
    ) | Set-Content -Encoding ASCII (Join-Path $ReleaseDir 'SHA256SUMS.txt')

    Write-Host ""
    Write-Host "Release bundle ready at: $ReleaseDir" -ForegroundColor Green
    Get-ChildItem $ReleaseDir | Format-Table Name, Length, LastWriteTime -AutoSize
} finally {
    Pop-Location
}
