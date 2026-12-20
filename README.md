# MiniProxy (Windows Only)

极简高性能 Windows 代理客户端：Tauri v2 (Rust) + Mihomo 内核 + 零框架原生前端（#0d1117 暗黑低饱和风，380x620）。

## 云端自动编译（本机零安装，推荐）

1. 在 GitHub 新建一个仓库（Public 或 Private 都可以）。
2. 将解压后的**所有文件和文件夹**（包含隐藏目录 `.github`）上传到仓库根目录。
   - 也可以在仓库页面点 **Add file -> Upload files** 直接拖拽上传（注意确认 `.github/workflows/build.yml` 一并上传了）。
3. 打开仓库的 **Actions** 标签页，等待 **Build Windows Installer** 跑完（首次约 3~5 分钟）。
4. 点进该次运行记录，在底部 **Artifacts** 下载 `MiniProxy-Windows`，解压得到 Windows 安装包 `*-setup.exe`，双击安装即可使用。

## 本机编译（可选）

1. 安装 [Rust (MSVC)](https://rustup.rs/) 与 Visual Studio Build Tools（勾选“使用 C++ 的桌面开发”）。
2. 运行一次 `cargo install tauri-cli --version "^2"`。
3. 双击 `build.bat`，会自动下载 `mihomo.exe` 并编译出 NSIS 安装包。

## 已内置功能

- 机场 YAML 订阅导入/刷新（原子替换，校验失败保留旧配置）
- 一键开关系统代理（WinINet API 立即生效，退出/崩溃/控制台终止自动恢复）
- Windows Job Object 绑定 `mihomo.exe`，防孤儿进程
- 实时上下行网速（`GET /traffic` 流式推送 + `tabular-nums` 等宽防跳动）
- 节点热切换（`PUT /proxies/{group}`，不重启内核）
- 并发批量测速（上限 6 并发，实时回填延迟，暗绿/暗琥珀/暗灰区分）
- 一键选最快节点并自动热切换
- 系统托盘点击显隐与安全退出菜单
- 本地混合端口 17890、controller 19090（避开 FlClash 的 7890/9090）；controller secret 首次运行随机生成并存本地 `%APPDATA%\miniproxy\secret.txt`
