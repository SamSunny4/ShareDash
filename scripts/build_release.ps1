param(
    [switch]$SkipWindows,
    [switch]$SkipAndroid
)

$ErrorActionPreference = 'Stop'

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot

function Test-CompatibleJavaHome {
    param([string]$Candidate)
    if (-not $Candidate -or -not (Test-Path (Join-Path $Candidate 'bin\java.exe'))) {
        return $false
    }
    $releaseFile = Join-Path $Candidate 'release'
    if (Test-Path $releaseFile) {
        $rel = Get-Content $releaseFile -Raw
        return ($rel -match 'JAVA_VERSION="(17|21)\.')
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
    if (Test-Path $ReleaseDir) {
        Remove-Item -Recurse -Force $ReleaseDir
    }
    New-Item -ItemType Directory -Force -Path $ReleaseDir | Out-Null

    Write-Host "=== Building ShareDash Release v$AppVersion ===" -ForegroundColor Cyan

    # 1. Setup Installer (also compiles release sharedash-gui.exe + sharedash.exe)
    if (-not $SkipWindows) {
        Write-Host "[1/4] Building Windows Setup Installer (ShareDash-Setup.exe)..." -ForegroundColor Yellow
        & (Join-Path $PSScriptRoot 'build_windows_installer.ps1')
        if ($LASTEXITCODE -ne 0) { throw "build_windows_installer.ps1 failed." }
    } else {
        Write-Host "[1/4] Reusing existing Windows binaries (-SkipWindows)..." -ForegroundColor Yellow
    }

    Copy-Item -Force (Join-Path $RepoRoot 'dist\ShareDash-Setup.exe') (Join-Path $ReleaseDir 'ShareDash-Setup.exe')

    # 2. Portable GUI EXE
    Write-Host "[2/4] Copying Portable GUI (ShareDash-Portable-GUI.exe)..." -ForegroundColor Yellow
    Copy-Item -Force (Join-Path $RepoRoot 'target\release\sharedash-gui.exe') (Join-Path $ReleaseDir 'ShareDash-Portable-GUI.exe')

    # 3. Portable CLI EXE
    Write-Host "[3/4] Copying Portable CLI (ShareDash-Portable-CLI.exe)..." -ForegroundColor Yellow
    Copy-Item -Force (Join-Path $RepoRoot 'target\release\sharedash.exe') (Join-Path $ReleaseDir 'ShareDash-Portable-CLI.exe')

    # 4. Android APK
    $ApkSrc = Join-Path $RepoRoot 'android\app\build\outputs\apk\debug\app-debug.apk'
    if (-not $SkipAndroid) {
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
    } else {
        Write-Host "[4/4] Reusing existing Android APK (-SkipAndroid)..." -ForegroundColor Yellow
    }

    if (-not (Test-Path $ApkSrc)) {
        throw "APK output not found at $ApkSrc"
    }
    Copy-Item -Force $ApkSrc (Join-Path $ReleaseDir 'ShareDash.apk')

    Write-Host ""
    Write-Host "Release bundle ready at: $ReleaseDir" -ForegroundColor Green
    Get-ChildItem $ReleaseDir | Format-Table Name, Length, LastWriteTime -AutoSize
} finally {
    Pop-Location
}
