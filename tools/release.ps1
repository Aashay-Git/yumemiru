# Packs YumeMiru-<version>.zip and its checksum, ready for a release. Nothing is uploaded.
#   tools\release.ps1               builds and packs into the folder "release"
#   tools\release.ps1 -To D:\out    another folder
param([string]$To)
$ErrorActionPreference = 'Stop'
$repo = Split-Path $PSScriptRoot
if (-not $To) { $To = Join-Path $repo 'release' }
$version = (Select-String -Path "$repo\Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$name = "YumeMiru-$version"
$folder = Join-Path $To $name
if (Test-Path $folder) { throw "$folder is already there. Move it away first." }
New-Item -ItemType Directory -Force "$folder\setup", "$folder\licences" | Out-Null

& "$repo\build.ps1" -To $folder
if (-not (Test-Path "$folder\YumeMiru.exe")) { throw 'Building failed.' }

Copy-Item "$repo\Setup.cmd", "$repo\Uninstall.cmd", "$repo\LICENSE", "$repo\THIRD_PARTY.md", "$repo\setup\Read me.txt" $folder
Copy-Item "$repo\setup\setup.ps1", "$repo\setup\uninstall.ps1", "$repo\setup\parts.json" "$folder\setup"
Copy-Item "$repo\licences\*" "$folder\licences"

$zip = Join-Path $To "$name.zip"
Compress-Archive -Path "$folder\*" -DestinationPath $zip -Force
$sum = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Set-Content "$zip.sha256" "$sum  $name.zip`n" -Encoding ascii -NoNewline
"$zip"
"SHA-256 $sum"
