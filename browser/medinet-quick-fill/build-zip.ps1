$ErrorActionPreference = 'Stop'
$src = Join-Path $PSScriptRoot 'extension'
$manifestPath = Join-Path $src 'manifest.json'
$manifest = Get-Content -LiteralPath $manifestPath -Raw -Encoding utf8 | ConvertFrom-Json
$version = $manifest.version
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Phiên bản tiện ích không hợp lệ.' }
$entries = @('manifest.json') + @($manifest.content_scripts.js) + @($manifest.content_scripts.css | Where-Object { $_ })
$entries = @($entries | Sort-Object -Unique)
$files = foreach ($entry in $entries) {
    if ($entry -notmatch '^[a-z0-9.-]+$' -or $entry -in @('.', '..')) { throw "Tên tệp không hợp lệ: $entry" }
    $file = Join-Path $src $entry
    $item = Get-Item -LiteralPath $file
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw "Tệp không hợp lệ: $entry" }
    $item.FullName
}
$dest = Join-Path $PSScriptRoot '../../dist/medinet-quick-fill'
$null = New-Item -ItemType Directory -Path $dest -Force
$dest = (Resolve-Path -LiteralPath $dest).Path
$zip = Join-Path $dest "Medinet-Dien-Nhanh-Chrome-Edge-v$version.zip"
Compress-Archive -LiteralPath $files -DestinationPath $zip -Force
Get-FileHash -LiteralPath $zip -Algorithm SHA256
