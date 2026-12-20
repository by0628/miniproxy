$ErrorActionPreference = "Stop"
$destDir = Join-Path $PSScriptRoot "src-tauri\binaries"
$destExe = Join-Path $destDir "mihomo-x86_64-pc-windows-msvc.exe"
New-Item -ItemType Directory -Force -Path $destDir | Out-Null

Write-Host "正在查询 Mihomo 最新版本..." -ForegroundColor Cyan
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/MetaCubeX/mihomo/releases/latest"
$asset = $release.assets | Where-Object { $_.name -match "^mihomo-windows-amd64-v\d+.*\.zip$" -or $_.name -match "^mihomo-windows-amd64-.*\.zip$" } | Select-Object -First 1

if (-not $asset) {
    throw "未找到 Windows amd64 ZIP 安装包，请手动下载放到: $destExe"
}

$zipPath = Join-Path $env:TEMP "mihomo.zip"
$tmpDir = Join-Path $env:TEMP "mihomo_extract"
if (Test-Path $tmpDir) { Remove-Item -Recurse -Force $tmpDir }

Write-Host "正在下载 $($asset.name) ..." -ForegroundColor Cyan
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $zipPath
Expand-Archive -Path $zipPath -DestinationPath $tmpDir -Force

$exe = Get-ChildItem -Path $tmpDir -Filter "*.exe" -Recurse | Select-Object -First 1
if (-not $exe) { throw "压缩包内未找到 exe 文件" }

Copy-Item -Path $exe.FullName -Destination $destExe -Force
Remove-Item -Force $zipPath
Remove-Item -Recurse -Force $tmpDir

Write-Host "完成！已放置到: $destExe" -ForegroundColor Green
