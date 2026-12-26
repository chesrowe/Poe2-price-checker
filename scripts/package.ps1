# Builds the release overlay and zips it for sharing:
#   dist\poe2-pricer-<version>-windows-x64.zip  (poe2-pricer.exe, README.md and the credits)
#   dist\poe2-pricer-<version>-windows-x64.exe  (the program alone: what the
#                                               app's updater downloads)
# Run from the repository: pwsh scripts\package.ps1
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
cargo build --release -p pricer-app
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
$stage = Join-Path $root "dist\poe2-pricer-$version"
Remove-Item -Recurse -Force $stage -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target\release\poe2-pricer.exe, README.md, CREDITS.md, THIRD-PARTY-LICENSES.txt $stage
$zip = Join-Path $root "dist\poe2-pricer-$version-windows-x64.zip"
Remove-Item -Force $zip -ErrorAction SilentlyContinue
Compress-Archive -Path "$stage\*" -DestinationPath $zip
$exe = Join-Path $root "dist\poe2-pricer-$version-windows-x64.exe"
Copy-Item target\release\poe2-pricer.exe $exe
Write-Output $zip
Write-Output $exe
