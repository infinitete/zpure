# 构建与验证 Zpurge 安装包

[安装、升级和卸载](../README.md#安装) · [打包脚本](../packaging/package.py) · [GitHub Actions](../.github/workflows/installers.yml)

版本号来自 `Cargo.toml`。脚本执行 `cargo build --locked --release`，检查可执行文件的 `--version` 输出，再生成安装包和 SHA-256 校验文件。默认输出在 `target/dist/`，自定义 Cargo 目标目录时输出在该目录的 `dist/` 下。

在 GitHub 的 Actions 页面手动运行 Installers，或推送 `v*` 标签，即可分别构建 Windows x64、macOS Universal、Linux x86_64 和 Linux ARM64。工作流只上传构建产物。请在成功的运行页面下载对应的 Artifacts。

## Linux

推荐在 x86_64 或 ARM64 主机上从仓库根目录执行以下命令。Docker Buildx 按主机架构构建，无需在宿主机安装 Rust、Python 或 nFPM。

```sh
docker buildx build -f packaging/linux/Dockerfile --output target/dist .
```

[构建镜像](../packaging/linux/Dockerfile) 使用 Ubuntu 20.04 的 glibc 2.31。DEB、RPM、pacman 和通用包共享同一份可执行文件。包管理器根据 [nFPM 配置](../packaging/linux/nfpm.yaml) 安装运行库。应用菜单使用 `zpurge.desktop` 和 hicolor 图标，不注册后台服务。通用包将程序安装到 `~/.local/lib/zpurge`，并在 `~/.local/bin` 和 `${XDG_DATA_HOME:-~/.local/share}` 下创建链接。

也可在装有 Rust stable、Python 3.8+、binutils、desktop-file-utils、nFPM 2.49.2 和 [GPUI 系统依赖](../packaging/linux/Dockerfile) 的 Linux 上直接构建。脚本用 `readelf` 读取程序引用的最高 glibc 符号版本，写入三个原生包的依赖。新系统上直接编译的包可能无法在较旧系统启动。Alpine 等纯 musl 环境不在预编译包支持范围内。

```sh
python3 packaging/package.py
bash packaging/linux/test-install.sh target/dist
```

Docker 构建会自动执行上面的安装测试。测试用临时主目录检查校验值、同名文件冲突、重复安装、菜单入口、图标、卸载和用户配置保留。桌面运行还需要与显卡匹配的 Vulkan 驱动、中文字体和桌面会话。若选择文件夹时没有弹窗，请检查 xdg-desktop-portal 和桌面对应的后端。

## Windows

在 Windows x64 上安装 Rust stable MSVC、Visual Studio C++ 构建工具、带 `fxc.exe` 的 Windows SDK、Python 3 和 NSIS 3。NSIS 可安装到默认目录，也可以把 `makensis.exe` 加入 PATH。在项目目录运行以下命令。

```powershell
python packaging/package.py
```

安装器使用当前用户的开始菜单和卸载注册表项。安装器与卸载器均支持 `/S` 静默模式。工作流会静默安装、检查快捷方式、运行已安装程序的 `--version` 并卸载。

## macOS

在 macOS 上准备 Rust stable、Python 3、完整 Xcode 和 Metal 编译工具。首次构建需要两个 Rust 目标。

```sh
rustup target add aarch64-apple-darwin x86_64-apple-darwin
python3 packaging/package.py
```

脚本使用 `lipo` 合并并检查两种架构，创建含图标和 Applications 链接的磁盘映像。构建时验证应用的本地签名以及 DMG 完整性。公开分发前如需受信任签名，需另行配置开发者证书和 Apple 公证。

## 核对下载

在解压后的构建产物目录中执行与系统对应的命令。Windows 请将输出和同名 `.sha256` 文件对照。

| 系统 | 命令 |
| --- | --- |
| Linux | `sha256sum -c ./*.sha256` |
| macOS | `shasum -a 256 -c ./*.sha256` |
| Windows PowerShell | `Get-FileHash .\*-setup.exe -Algorithm SHA256` |

## 验证范围

0.1.0 的 x86_64 包已在 Ubuntu 20.04、Debian 12、Fedora、Rocky Linux 9、openSUSE Tumbleweed 和 Arch Linux 容器中安装、运行版本检查并卸载。Debian 12 另通过 X11 虚拟桌面检查主窗口和通用包菜单入口。其他同系发行版按依赖兼容性列出。

Windows x64 和 Linux ARM64 已通过 Rust 交叉编译检查，Windows 的 NSIS 安装脚本和图标资源也已单独编译。Windows、macOS 和 Linux ARM64 的原生安装仍需对应平台验证。

图标沿用界面所用的 Lucide Cat，安装包包含[图标许可](../packaging/LICENSE-LUCIDE)。
