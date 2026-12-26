# Récupère adb pour Windows, fichiers et licences, dans le dossier donné.
param([Parameter(Mandatory)][string]$Dossier)
$ErrorActionPreference = "Stop"

$version = "37.0.3"
$empreinte = "89d108360a3bf2924d3bea837239edaccc22fd6ff5befd3787c4348a9fe4f09d"
$archive = Join-Path ([IO.Path]::GetTempPath()) "platform-tools-$version.zip"
$extrait = Join-Path ([IO.Path]::GetTempPath()) "platform-tools-$version"

curl.exe -fsSL --retry 5 -o $archive "https://dl.google.com/android/repository/platform-tools_r$version-win.zip"
if ($LASTEXITCODE) { throw "téléchargement d'adb : code $LASTEXITCODE" }
if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $empreinte) { throw "adb : empreinte inattendue" }
Expand-Archive $archive $extrait -Force
New-Item -ItemType Directory -Force $Dossier, "$Dossier\licences" | Out-Null
"adb.exe", "AdbWinApi.dll", "AdbWinUsbApi.dll" | ForEach-Object { Copy-Item "$extrait\platform-tools\$_" $Dossier }
Copy-Item "$extrait\platform-tools\NOTICE.txt" "$Dossier\licences\adb-NOTICE.txt"
