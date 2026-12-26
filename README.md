# Zpurge

用 Rust 和 [GPUI Kit 1.1](https://gpui-kit.com/docs/installation/) 编写的中文桌面磁盘管理工具。交互参考 [RabbittuX/purrge](https://github.com/RabbittuX/purrge) 的公开功能说明和桌面截图。应用独立实现，不依赖 Purrge 的脚本、服务或配置。

![Zpurge 概览](docs/screenshots/overview.png)

[清理审查](docs/screenshots/review.png) · [深色模式下的确认窗口](docs/screenshots/confirm-dark.png)

## 安装

从 [Installers 工作流](.github/workflows/installers.yml) 的构建产物中下载对应平台的压缩包并解压，或按[打包说明](docs/packaging.md)在本地生成。安装包和同名的 `.sha256` 文件放在一起。升级前先从托盘选择「退出 Zpurge」，并停止独立守护进程，使用相同安装方式覆盖升级。卸载会保留配置和保护名单。

- **Windows 10/11 x64**　双击 `Zpurge-*-windows-x64-setup.exe`，安装到当前用户的 `%LOCALAPPDATA%\Programs\Zpurge`。从开始菜单启动，在「设置 → 应用」中卸载。
- **macOS 12 及以上**　Intel 和 Apple Silicon 共用 `Zpurge-*-macos-universal.dmg`。打开磁盘映像，将 Zpurge 拖到 Applications，推出映像后从「应用程序」启动。卸载时将应用移到废纸篓。

当前 Windows 包未签名，macOS 应用只有本地签名，未做 Apple 公证。系统可能提示来源未知或阻止打开。请确认下载来源并核对校验值。

### Linux

支持 x86_64（amd64）和 ARM64（aarch64）桌面。以下命令在只放有目标版本和架构的安装包目录执行。安装后在应用菜单中搜索 Zpurge，或运行 `zpurge`。

| 发行版 | 安装 | 卸载 |
| --- | --- | --- |
| Ubuntu 20.04+、Debian 11+、Linux Mint 20+ | `sudo apt install ./zpurge_*.deb` | `sudo apt remove zpurge` |
| Fedora、RHEL / Rocky / AlmaLinux 9+ | `sudo dnf install ./zpurge-*.rpm` | `sudo dnf remove zpurge` |
| openSUSE Leap 15.6+ / Tumbleweed | `sudo zypper install ./zpurge-*.rpm` | `sudo zypper remove zpurge` |
| Arch Linux、Manjaro | `sudo pacman -U ./zpurge-*.pkg.tar.zst` | `sudo pacman -R zpurge` |

其他使用 glibc 2.31 及以上的发行版，或没有管理员权限时，选用通用包。不要加 `sudo`。

```sh
tar -xzf zpurge-*-linux-*.tar.gz
bash zpurge-*-linux-*/install.sh
~/.local/bin/zpurge --version
```

通用包可用 `bash ~/.local/lib/zpurge/install.sh --uninstall` 卸载。

需要 Wayland 或 X11 桌面、可用的 Vulkan 驱动和中文字体。通用包需要自行准备 libxcb、libxkbcommon（含 X11 扩展）、Wayland 客户端库、Vulkan 加载器、Fontconfig 和 xdg-utils。目录选择器需要可用的桌面门户。详见[依赖及验证范围](docs/packaging.md)。

## 源码运行

在项目目录执行以下命令。首次构建 GPUI 和图形依赖需要数 GB 空间。

```sh
cargo run --locked
```

已在 Debian 13、Rust 1.101 上构建和验证。构建工具和系统库请参考 [GPUI Kit 安装说明](https://gpui-kit.com/docs/installation/)。

## 从扫描到清理

1. 在「设置」中添加要保护的目录。需要检查其他文件夹时，可添加主目录内的普通子目录。
2. 在「概览」选择快速扫描或全盘体检。扫描在后台运行，可取消。全盘体检耗时取决于文件数量。
3. 打开「清理审查」，按类别筛选，点击文件夹图标定位内容。盾牌图标将单项加入保护名单并取消勾选。仅预选已知可重建缓存，个人文件和未知缓存需要手动选择。
4. 关闭相关应用，点「移至回收站」。确认窗口列出**所有筛选下**的已选路径。逐项复核后才请求系统回收站处理，操作失败时跳过并报告原因。Zpurge 不会主动清空回收站。

**移入回收站通常不会立即释放容量。** 需要恢复文件时，在系统回收站中还原。确认不再需要后，再手动清空回收站。

### 扫描范围

- 快速扫描覆盖 npm、pip、uv、Yarn、Go、浏览器等已知缓存路径，并检查下载、桌面、文档、视频、额外目录和用户缓存目录的直接子项。文件夹大小递归统计。普通项目默认从 500 MB 起显示。
- 全盘体检额外检查主目录中的可见文件及普通文件夹的直接子项，统计主目录所在磁盘上占用最大的六个一级路径。磁盘统计不会把系统目录添加到清理清单。
- 目录中发现版本库标记、链接、特殊文件、跨设备路径、受保护内容或无法完整读取的内容时，锁定对应项目。扫描不会跟随符号链接。复核比较名称、类型、大小、修改时间等元数据，Unix 还比较设备号、inode 和状态变更时间。不会逐字节读取文件内容。复核与系统移动是两个操作，清理时请避免并发写入。
- 候选项自身的路径含非 UTF-8 字节、换行符或双向文本控制符等无法可靠显示的字符时，应用会转义显示并锁定该项。目录选择器也会拒绝把这类路径写入配置。
- 使用十进制单位。列表显示文件逻辑大小，稀疏文件、硬链接、系统保留空间及权限限制可能导致统计值与实际可释放空间不同。

## 系统托盘与空间守护

启动桌面应用后，可以从系统托盘（macOS 菜单栏）查看最近一次检查的剩余空间和提醒线，立即检查、暂停或开启守护。菜单还可以发起快速扫描、全盘体检，或打开清理审查、性能与网速、AI 引擎和设置。清理仍须在窗口中确认。

托盘可用时，关闭窗口默认保留应用、正在进行的任务和审查勾选。选择「显示主窗口」或再次启动 Zpurge 即可恢复。应用检测到托盘服务中断后会重新打开已收起的窗口。

要完全退出，选择「退出 Zpurge」，也可以在「设置 → 关闭窗口时」选择「退出应用」。托盘不可用时，关闭窗口会退出应用。如果文件正在移入回收站，托盘的退出选项会暂时禁用。此时关闭窗口触发的退出会等到清理完成并记录结果。

Linux 托盘依赖桌面的 StatusNotifierItem 支持。Wayland 下，Zpurge 会使用托盘宿主提供的激活令牌请求前置窗口。宿主没有提供令牌或桌面环境拒绝切换焦点时，可能需要从任务栏切换到 Zpurge。

默认每 30 分钟检查一次主目录所在磁盘，剩余空间**小于或等于 15 GB** 时发送系统通知，重复提醒间隔为 6 小时。在「设置 → 空间提醒与扫描」中可以调整这三项。开启守护或在守护期间修改提醒线会立即检查，仍遵守重复提醒间隔。驻留托盘时，已开启的守护继续运行。「性能与网速」仅在窗口打开且显示该页面时每秒采样 CPU、内存和各网卡的流量，按进程名称合并内存排行。

### 独立守护

若不需要窗口和托盘，可单独启动守护进程，按 Ctrl+C 停止。程序不会自动安装系统服务或注册开机启动。

```sh
cargo run --locked -- --guard
```

安装后 Linux 可运行 `zpurge --guard`，macOS 可运行 `/Applications/Zpurge.app/Contents/MacOS/zpurge --guard`。Windows 安装版使用图形子系统，在 PowerShell 执行 `$guard = Start-Process "$env:LOCALAPPDATA\Programs\Zpurge\zpurge.exe" -ArgumentList '--guard' -PassThru`，在同一会话执行 `Stop-Process -Id $guard.Id` 停止。

独立守护每 15 秒检查一次是否到期，桌面应用运行期间（包括驻留托盘时）让出检查工作。两者共用配置和提醒冷却记录。系统通知服务接受请求后才开始冷却，发送失败时下次检查可以重试。配置写入失败时，独立守护在当前进程内保留冷却记录，重启后可能再次提醒。守护只读取容量，不扫描个人目录、调用 AI 或自动清理。系统通知需要当前桌面会话支持。

配置、保护路径和最近 100 条活动摘要保存在系统配置目录的 `zpurge/state.json` 中。Linux 默认路径为 `~/.config/zpurge/state.json`。审查明细、AI 建议和勾选状态仅保留到退出，重新启动后需再次扫描。

## 可选 AI 分析

默认使用本地规则。若要请求 AI 建议，请先自行安装并登录 Codex、OpenCode、ZCode 或 WorkBuddy 的命令行工具，确保对应的 `codex`、`opencode`、`zcode` 或 `codebuddy` 在应用的 PATH 中；若 `zcode` 指向 ZCode 桌面应用，会改用其内置 CLI，未在 PATH 中找到 ZCode 时也会检查常见桌面安装位置。选择引擎后，在审查页主动点击分析。检测结果只代表找到可启动命令，不代表登录或调用会成功。

应用为最多 40 个可选项生成编号、类别、大小和距修改天数，提示中不含文件名、路径或内容。命令行工具可能联网并使用账号额度。Codex 使用只读沙箱；OpenCode 使用独立服务、内存数据库和不调用工具的分析代理，禁用工具、MCP、插件、技能和搜索；ZCode 使用计划模式并禁用内置工具及会话控制工具；CodeBuddy 使用关闭工具的参数。返回结果仅用于展示建议。更换引擎或启动新分析时清除上次建议。标准输出超过 64 KiB、超时、CLI 版本不兼容、登录失效或输出格式不符时仍可使用本地规则。

## 验证

[托盘与空间提醒审计报告](docs/tray-audit.md)和[首版审计报告](docs/audit.md)记录了问题、回归验证和仍需注意的风险。

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
# Linux 上使用真实的 Vulkan 离屏渲染器，截图输出至 target/page-*.png
cargo test --locked render_desktop -- --ignored
```

测试使用临时目录构造缓存和个人文件，Linux 回收站测试在子进程中隔离 XDG 数据目录。界面测试覆盖筛选、勾选、保护、取消、确认前文件变化和设置持久化。测试不会向 AI 服务发起请求。
