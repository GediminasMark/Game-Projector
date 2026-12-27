# Game Projector – first install on Windows. After this the app updates itself from GitHub.
#
#   powershell -ExecutionPolicy Bypass -File install.ps1 -Repo savininkas/Game-Projector
#   (private repo: add -Token <fine-grained token with Contents: read>)
#
# Downloads the latest release's game-projector.exe to %LOCALAPPDATA%\Programs\GameProjector and
# starts it. Turn on "Paleisti kartu su Windows" in its settings to have it in the tray at logon.
param(
    [Parameter(Mandatory = $true)][string]$Repo,
    [string]$Token = ""
)
$ErrorActionPreference = "Stop"
$dir = Join-Path $env:LOCALAPPDATA "Programs\GameProjector"
$exe = Join-Path $dir "game-projector.exe"

$headers = @{ "Accept" = "application/vnd.github+json"; "User-Agent" = "game-projector-install" }
if ($Token) { $headers["Authorization"] = "Bearer $Token" }

$release = Invoke-RestMethod -Headers $headers "https://api.github.com/repos/$Repo/releases/latest"
$asset = $release.assets | Where-Object { $_.name -eq "game-projector.exe" } | Select-Object -First 1
if (-not $asset) { throw "Release $($release.tag_name) neturi game-projector.exe" }

New-Item -ItemType Directory -Force -Path $dir | Out-Null
$headers["Accept"] = "application/octet-stream"
Write-Host "Parsisiunčiama $($release.tag_name)..."
Invoke-WebRequest -Headers $headers -Uri $asset.url -OutFile "$exe.new"

if ($asset.digest -and $asset.digest.StartsWith("sha256:")) {
    $want = $asset.digest.Substring(7).ToLower()
    $got = (Get-FileHash -Algorithm SHA256 "$exe.new").Hash.ToLower()
    if ($want -ne $got) { Remove-Item "$exe.new"; throw "SHA-256 nesutampa" }
}

Get-Process game-projector -ErrorAction SilentlyContinue | Stop-Process -Force
Move-Item -Force "$exe.new" $exe
Unblock-File $exe

# Private repo: give the app the token too, so it can update itself.
if ($Token) {
    $cfgDir = Join-Path $env:APPDATA "GameProjector"
    $cfgPath = Join-Path $cfgDir "config.json"
    New-Item -ItemType Directory -Force -Path $cfgDir | Out-Null
    $cfg = if (Test-Path $cfgPath) { Get-Content $cfgPath -Raw | ConvertFrom-Json } else { [pscustomobject]@{} }
    $cfg | Add-Member -Force -NotePropertyName github_token -NotePropertyValue $Token
    # No BOM: the app's JSON reader would reject it.
    [IO.File]::WriteAllText($cfgPath, ($cfg | ConvertTo-Json -Depth 10), (New-Object Text.UTF8Encoding $false))
}

# Start menu shortcut.
$lnk = Join-Path ([Environment]::GetFolderPath("Programs")) "Game Projector.lnk"
$sh = New-Object -ComObject WScript.Shell
$s = $sh.CreateShortcut($lnk); $s.TargetPath = $exe; $s.WorkingDirectory = $dir; $s.Save()

Write-Host "Įdiegta: $exe ($($release.tag_name))" -ForegroundColor Green
Start-Process $exe
