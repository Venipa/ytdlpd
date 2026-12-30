# Builds the Windows portable zip and installer: release exe + shipped python runtime -> zip, Inno Setup.
# Usage: pwsh scripts/package-windows.ps1 [-Arch x64|arm64] [-Out <dir>] [-Iscc <path>] [-SkipBuild]
# Needs: rustup, bun, Inno Setup 6 (ISCC.exe on PATH or in %LOCALAPPDATA%\Programs\Inno Setup 6 / Program Files).
param(
  [ValidateSet('x64', 'arm64')][string]$Arch = 'x64',
  [string]$Out,
  [string]$Iscc,
  [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
$desktop = Split-Path $PSScriptRoot -Parent
$repo = Split-Path (Split-Path $desktop -Parent) -Parent
$triple = if ($Arch -eq 'arm64') { 'aarch64-pc-windows-msvc' } else { 'x86_64-pc-windows-msvc' }
if (-not $Out) { $Out = Join-Path $desktop "dist" }
# .NET's zip calls resolve a relative path against the process folder, not this one
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$stage = Join-Path $Out "stage-windows-$Arch"
$version = ((Select-String -Path (Join-Path $desktop 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value)

Push-Location $desktop
try {
  # the dev runtime keeps libs (needed to link); the stage below drops it
  bun scripts/setup.ts --triple $triple
  if ($LASTEXITCODE) { throw 'setup failed' }
  if (-not $SkipBuild) {
    cargo build -p ytdlpd --release --locked --target $triple
    if ($LASTEXITCODE) { throw 'cargo build failed' }
  }
} finally { Pop-Location }

$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $desktop 'target' }
$rel = Join-Path $target "$triple\release"
if (-not (Test-Path (Join-Path $rel 'ytdlpd.exe'))) { $rel = Join-Path $target 'release' } # host build without --target
# a stale or half-removed stage would mix old files into the installer: fail loudly instead
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item (Join-Path $rel 'ytdlpd.exe') $stage
Get-ChildItem $rel -Filter '*.dll' | Where-Object { $_.Name -match '^(python|vcruntime)' } | Copy-Item -Destination $stage
Copy-Item (Join-Path $desktop "runtime\$triple\python") (Join-Path $stage 'python') -Recurse
Remove-Item (Join-Path $stage 'python\libs') -Recurse -Force -ErrorAction SilentlyContinue
Copy-Item (Join-Path $repo 'THIRD-PARTY.md'), (Join-Path $repo 'LICENSE') $stage

# the staged tree must run on its own (no python on PATH needed)
# the release exe is a GUI-subsystem app, so `&` may not wait for it: wait explicitly for the exit code
$selftest = Start-Process -FilePath (Join-Path $stage 'ytdlpd.exe') -ArgumentList '--self-test' -NoNewWindow -Wait -PassThru
if ($selftest.ExitCode -ne 0) { throw "self-test of the staged tree failed (exit $($selftest.ExitCode))" }

# portable: a copy of the stage plus the marker that keeps all data beside the exe. Never the stage
# itself: the marker must not reach the installer
$portable = Join-Path $Out "portable-windows-$Arch"
if (Test-Path $portable) { Remove-Item $portable -Recurse -Force }
$top = Join-Path $portable "ytdlpd-$version"
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $stage $top -Recurse
Set-Content (Join-Path $top 'portable.txt') 'Because of this file, ytdlpd keeps its settings, history, tools, cookies and logs in the data folder beside ytdlpd.exe.'
$zip = Join-Path $Out "ytdlpd-$version-windows-$Arch-portable.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($portable, $zip)
Remove-Item $portable -Recurse -Force
# what people unpack must run too
$check = Join-Path ([IO.Path]::GetTempPath()) "ytdlpd-portable-check-$PID"
[IO.Compression.ZipFile]::ExtractToDirectory($zip, $check)
$selftest = Start-Process -FilePath (Join-Path $check "ytdlpd-$version\ytdlpd.exe") -ArgumentList '--self-test' -NoNewWindow -Wait -PassThru
Remove-Item $check -Recurse -Force
if ($selftest.ExitCode -ne 0) { throw "self-test of the unpacked zip failed (exit $($selftest.ExitCode))" }
Write-Host "portable: $zip"

if (-not $Iscc) {
  $Iscc = (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source
  if (-not $Iscc) {
    $Iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
  }
}
if (-not $Iscc) { throw 'ISCC.exe not found: install Inno Setup 6 or pass -Iscc' }
& $Iscc "/DStage=$stage" "/DVersion=$version" "/DArch=$Arch" "/DOut=$Out" (Join-Path $PSScriptRoot 'inno\ytdlpd.iss')
if ($LASTEXITCODE) { throw 'ISCC failed' }
Write-Host "installer: $(Join-Path $Out "ytdlpd-$version-windows-$Arch-setup.exe")"
