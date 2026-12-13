# Rook

**Windows 开源脚本控制台** · 在一个窗口里运行脚本、看实时输出、排查错误，随时重启或停止整组进程。

[下载安装版](https://github.com/yuanarcsin/Rook/releases/download/v0.2.1/Rook_0.2.1_x64-setup.exe) · [下载便携版](https://github.com/yuanarcsin/Rook/releases/download/v0.2.1/Rook_0.2.1_x64-portable.zip) · [0.2.1 更新日志](CHANGELOG.md) · [使用示例](#使用示例)

https://github.com/user-attachments/assets/bef12542-6775-4cef-aab8-fca438be77cd

[下载高清宣传片](https://github.com/yuanarcsin/Rook/releases/download/v0.2.1/Rook.mp4) · 36 秒 · 1080p

## 从一个脚本开始

1. 将脚本文件拖入控制台，或按 `Ctrl+N`。Rook 会预填常见脚本的解释器、参数和工作目录。也可以手动填写命令。
2. 选择运行方式。默认仅保存，勾选「创建后立即运行」可直接查看执行结果。
3. 点击脚本行的终端图标展开输出。在「完整日志」中按 `Ctrl+F` 查找错误，查看命中行的前后文。
4. 在控制台按 `Ctrl+F` 搜索名称、文件名或 PID。右上角「…」中的批量启停只作用于当前筛选结果中可执行相应操作的脚本。

| 你要做什么 | 运行方式 | 完成或出错后 |
| --- | --- | --- |
| 导出报表、整理文件 | 运行一次 | 进程退出后停止，保留输出和退出状态 |
| 监听目录、运行本地服务 | 常驻运行 | 按策略重试异常退出的进程，可设置健康检查和运行时段 |
| 先检查数据，再采集、验证并触发下一步 | 分阶段任务 | 每个动作返回回执，可查看等待原因、取消或重试 |

每个运行实例都使用独立的 Windows Job Object。手动停止时，Rook 会回收该实例的进程树，并取消对应的自动重试。其他使用同一个解释器的脚本可以继续运行。

**关闭窗口后脚本仍在运行。** 点击托盘图标可重新打开控制台。从托盘退出 Rook 会停止受管脚本。

## 安装与升级

支持 Windows 10 1809 及以上版本和 Windows 11 x64，需安装 [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。Python、Node.js、Java 等运行环境按脚本需要自行安装。

- **安装版**面向当前 Windows 用户，默认安装到 `%LOCALAPPDATA%\Rook`。
- **便携版**请完整解压，保留 `Rook.exe` 同目录的 `WebView2Loader.dll` 和 `plugins`，然后双击 `Rook.exe`。
- **升级前**先备份配置文件与数据目录里的 `state.json`，等重要任务完成后从托盘退出旧版。便携版请保留自己的 `Rook.toml`。新版首次保存时会将旧配置写为 v3，详见[迁移说明](CHANGELOG.md#从-010-升级)。

当前版本需手动更新，安装包未签名。可在下载目录用 PowerShell 计算 SHA-256，与 [发布页的校验文件](https://github.com/yuanarcsin/Rook/releases/download/v0.2.1/SHA256SUMS.txt) 核对。

```powershell
Get-FileHash .\Rook_0.2.1_x64-setup.exe -Algorithm SHA256
```

## 使用示例

### 让脚本按顺序运行

打开「脚本编排」，从脚本库点选或拖入脚本，连接上下游节点，再按 `Ctrl+S` 保存。可以拖动画布、缩放或「自动排列」。将节点移出画布会断开相关连接，脚本仍保留在控制台。

以[采集清单与生成日报](examples/job-chain/README.md)为例，先让采集任务等待本地数据源通过 HTTP 检查，再让日报订阅采集任务的成功结果。这样数据源尚未就绪时采集会等待，验证失败时也不会生成日报。

### 按时运行与夜间轻量模式

在脚本详情的「运行时段」中设置星期和起止时间。常驻服务进入时段时自动启动一次，离开时停止。启用时段后，`auto_start` 不再决定该服务何时启动。起止时间可以跨午夜。

在「设置」中开启夜间轻量模式，可按脚本策略延后分阶段任务。支持轻量模式的常驻服务可以读取运行上下文，主动降低工作量。

「控制台 → … → 导入插件清单」中还可以选用[夜间资源守护](examples/night-resource-monitor/README.md)。它默认只监测和记录资源占用，向应用请求关闭需要单独授权。

### 健康探测

常驻服务可以检查进程存活、访问 HTTP 端点或读取心跳文件。若脚本需要扫码登录，可在心跳中报告 `login_required`，让 Rook 保留进程并提示人工处理。

安装 Node.js 后，在「控制台 → … → 导入插件清单」中选择 [心跳示例的清单](examples/heartbeat-demo/rook.plugin.toml)，预览后导入并启动。请保留清单旁的 [agent.mjs](examples/heartbeat-demo/agent.mjs)。

## 脚本配置

界面和文本编辑器使用同一份 TOML 配置。默认读取 `%APPDATA%\Rook\config.toml`。程序同目录的 `Rook.toml` 优先，`--config` 指定的路径优先级最高。默认数据目录为 `%LOCALAPPDATA%\Rook`，可用 `--data-dir` 指定独立目录。

下面是一份独立配置。将 `working_dir` 改为脚本所在目录，再手动启动。向已有 v3 配置添加脚本时，只需追加从 `[[tasks]]` 开始的内容。

```toml
version = 3

[[tasks]]
id = "watch-files"
name = "文件监听"
kind = "service"
command = "node"
args = ["watch.mjs"]
working_dir = "D:/scripts"
auto_start = false

[tasks.health]
type = "process"

[tasks.restart]
mode = "on-failure"
max_consecutive_failures = 5
```

普通脚本使用 `kind = "service"`。「运行一次」对应 `restart.mode = "never"`。分阶段任务使用 `kind = "job"`，需要额外定义动作和回执，参阅[完整配置](examples/job-chain/config.example.toml)。

默认监听配置文件变化，保存时检查版本冲突。数据目录、配置路径和 `watch_config` 等启动选项需要重启 Rook 才会生效。

### 脚本契约

直接运行普通脚本无需改代码。需要和 Rook 交换状态时，使用以下环境变量。`CAMPUS_SENTRY_` 前缀保留用于兼容已有脚本。

| 环境变量 | 用途 |
| --- | --- |
| `CAMPUS_SENTRY_INSTANCE_ID` | 当前进程实例标识 |
| `CAMPUS_SENTRY_START_REASON` | 本次启动原因 |
| `CAMPUS_SENTRY_WINDOW_END` | 启用运行时段且可计算结束时间时提供，格式为 RFC 3339 |
| `CAMPUS_SENTRY_HEARTBEAT` | 启用心跳检查时提供的文件路径 |
| `CAMPUS_SENTRY_CONTEXT` | 指向 UTF-8 JSON 运行上下文，包含服务的工作模式或任务的当前动作 |

心跳文件中写入一条 JSON。`instance` 使用当前实例标识，`seq` 每次递增。建议先写临时文件再原子替换，避免读到半截数据。

```json
{"instance":"当前实例标识","seq":42,"ts":"2026-12-13T10:30:00Z","status":"ok","detail":"入库完成"}
```

分阶段任务的每个动作都要在退出前向上下文指定的 `result_path` 写入[结果回执](examples/job-chain/README.md#文件与回执)。只返回退出码 0 会被判为缺少回执。

## 开发与测试

桌面端采用 Tauri 2、Rust 和 Svelte 5。准备 Node.js 22+、项目指定的 pnpm 11、[Rust 工具链](rust-toolchain.toml)、MSVC C++ 构建工具及 WebView2。

```powershell
pnpm install --frozen-lockfile
pnpm tauri:dev
```

开发版使用 `src-tauri/.dev-data/` 隔离数据。只调试界面可运行 `pnpm dev`，浏览器使用演示数据。执行以下命令检查代码并构建 Windows 安装包。

```powershell
pnpm check
pnpm test
pnpm check:types
cargo fmt --manifest-path src-tauri/Cargo.toml --all --check
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked
pnpm tauri build
```

安装包生成在 `src-tauri/target/release/bundle/nsis/`。`pnpm tauri build --no-bundle` 可跳过安装器构建。

## 已知限制

Rook 在当前登录会话中运行。按脚本提权尚未实现，`elevated` 字段不会改变权限。系统通知依赖与程序匹配的开始菜单快捷方式，应用内仍可查看通知。

## 开源许可

Copyright © 2026 Rook contributors

自 0.2.1 起，Rook 采用 [GNU Affero General Public License v3.0](LICENSE)（`AGPL-3.0-only`）。允许商业使用和收费分发。分发受许可约束的修改版时，须按同一许可授权。分发二进制时，须按第 6 条提供对应源码。

如果修改后的 Rook 支持用户通过网络远程交互，须按第 13 条向这些用户显著提供免费获取该版本对应源码的途径。完整条款见 [LICENSE](LICENSE)，第三方组件遵循各自的许可。

[本版源码与构建说明](https://github.com/yuanarcsin/Rook/tree/v0.2.1) · [版权声明](NOTICE.txt)
