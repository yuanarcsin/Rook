# 夜间资源守护

打开「控制台 → … → 导入插件清单」，选择内置的「夜间资源守护」或本目录的 [rook.plugin.toml](rook.plugin.toml)。默认每天 23:00 至次日 07:00 由 Rook 启停，运行时段可以在脚本详情的「运行时段」修改。想立刻看看采样结果时，可以在控制台手动启动，并打开脚本日志。手动启动遵循 Rook 的通用规则，可以在时段外运行。

脚本默认每 30 秒采集一次系统 CPU、物理内存占用和当前会话的键鼠空闲时间，压力升高时记录主要占用进程。电脑休眠期间脚本随系统暂停，恢复时重新计算持续高占用时间。

由 Rook 启动时，脚本在完成采样后更新心跳，供 Rook 检测采样停滞。心跳有效期为 180 秒，覆盖最长 120 秒的采样间隔。

## 授权关闭

首次运行只监测。确认某个应用可以在无人值守时安全关闭后，到脚本编辑的「环境变量」新增 `ROOK_MONITOR_CLOSE_APPS`，值填写可执行文件的完整本机路径。多个路径用英文分号分隔，例如 `D:\Apps\Example\Example.exe;D:\Tools\Demo\Demo.exe`。要额外保护应用，可填写 `ROOK_MONITOR_PROTECT_APPS`，格式相同。保存后按 Rook 的配置生效策略重启脚本。

系统压力和授权应用的占用需在同一指标上持续达到设定时间。当前用户空闲期间，脚本才会验证目标进程的路径、启动时间、用户和会话，然后发送普通的关闭窗口请求。应用自己的保存提示或取消操作仍然有效。每次运行对同一路径最多成功发出一次请求，两次成功请求至少相隔 15 分钟。系统关键进程、Windows 目录下的程序、内置名单和自定义保护名单中的应用、其他用户或会话的进程、提升权限的进程均受保护。

## 可选环境变量

| 变量 | 默认值 | 范围 |
| --- | --- | --- |
| `ROOK_MONITOR_SAMPLE_SECONDS` | 30 秒 | 5–120 秒 |
| `ROOK_MONITOR_SUSTAINED_SECONDS` | 120 秒 | 30–3600 秒 |
| `ROOK_MONITOR_CPU_PERCENT` | 30% | 1–100% |
| `ROOK_MONITOR_MEMORY_PERCENT` | 90% | 50–100% |
| `ROOK_MONITOR_IDLE_MINUTES` | 10 分钟 | 5–120 分钟 |

CPU 指标使用整机逻辑处理器容量。采用多个处理器组的设备只使用内存指标进行判断，并在日志里记录 CPU 指标不可用。内存占用按工作集判断，实际释放量取决于应用。

在此目录运行以下命令可执行一次只读采样。

```powershell
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File .\monitor.ps1 -SampleCount 1
```
