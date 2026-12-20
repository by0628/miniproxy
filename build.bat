@echo off
chcp 65001 >nul
cd /d "%~dp0"

if not exist "src-tauri\binaries\mihomo-x86_64-pc-windows-msvc.exe" (
    echo [1/2] 未检测到 mihomo 内核，正在自动下载...
    powershell -ExecutionPolicy Bypass -File "download-mihomo.ps1"
    if errorlevel 1 (
        echo 下载失败，请手动将 mihomo.exe 重命名为 mihomo-x86_64-pc-windows-msvc.exe 放到 src-tauri\binaries\
        pause
        exit /b 1
    )
)

echo [2/2] 正在编译极简 Windows 安装包 (release)...
cargo tauri build
if errorlevel 1 (
    echo 编译失败，请确认已安装 Rust 和 Tauri CLI: cargo install tauri-cli --version "^2"
    pause
    exit /b 1
)

echo 构建完成！安装包位于 src-tauri\target\release\bundle\nsis\
pause
