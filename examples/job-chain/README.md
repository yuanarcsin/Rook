# 本地数据源 → 采集清单 → 生成日报

这个示例使用 Rook 0.2.1 的[配置文件](config.example.toml)（`version = 3`）演示两种编排关系。

- 「采集清单」等待「本地数据源」的 HTTP 检查通过后才开始执行（`requires_ready`）。
- 「生成日报」在「采集清单」验证成功后自动排队（`after_success`）。每份日报对应一次采集。

## 手工运行

先按[项目说明](../../README.md)准备开发环境，安装 Node.js 22+ 和项目依赖。确认本机端口 `8765` 空闲，然后在仓库根目录用 PowerShell 创建临时工作目录并启动开发版 Rook。示例脚本只读写本地样本，配置和运行数据都放在打印出的临时目录里。

```powershell
$demo = Join-Path ([System.IO.Path]::GetTempPath()) ("rook-job-chain-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $demo | Out-Null
Copy-Item examples/job-chain/*.mjs,examples/job-chain/config.example.toml $demo
'{"ready":false,"count":24}' | Set-Content -Encoding ascii "$demo/source.json"
Write-Output $demo
pnpm exec tauri dev --config src-tauri/tauri.dev.conf.json -- -- --profile dev --config "$demo/config.example.toml" --data-dir "$demo/data"
```

1. 在控制台点击「采集清单」的「运行」。数据源返回 HTTP 503 时，打开该脚本的「运行详情」，可以看到「等待所需服务就绪」。此时 `out/actions.jsonl` 尚未创建。
2. 在另一个 PowerShell 窗口把临时目录里的 `source.json` 内容改为 `{"ready":true,"count":24}`。可运行 `Invoke-RestMethod http://127.0.0.1:8765/ready` 看就绪响应。每秒一次的探测通过后，原采集按 `check_source`、`list_files`、`write_index`、`verify_index` 执行。
3. 采集成功后查看「生成日报」。示例将日报的夜间策略设为 `defer`，23:00 至次日 07:00 之间可点「立即运行」继续，或等到夜间时段结束。打开 `out/<日报 run_id>/report.json`，其中 `parent_run_id` 指向 24 项清单。
4. 将 `count` 改成 25，再次运行「采集清单」。等日报完成后，比较两份 `report.json`。二者有不同的父 ID，记录数分别为 24 和 25。
5. 分别在 `source.json` 中加上 `"scenario":"skip"`、`"scenario":"verify_fail"` 或 `"scenario":"missing_receipt"` 再触发。可从 `out/actions.jsonl` 观察前置跳过仅启动一次、验证失败停在 `verify_index`、缺回执在前置阶段失败。三次均没有新的日报运行。把 `scenario` 改回 `"ok"` 恢复成功路径。

要让采集在进入运行时段时自动触发，打开临时目录中的 `config.example.toml`，把采集的 `trigger` 改为 `{ type = "window_enter" }`。在采集的 `[tasks.job]` 后、日报的 `[[tasks]]` 前插入以下时段。可把开始时间设在几分钟后，观察队列变化。同一个时段只会自动触发一次。

```toml
[tasks.schedule]
enabled = true
[[tasks.schedule.windows]]
days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
start = "23:30"
end = "00:30"
```

## 文件与回执

- `out/<采集 run_id>/files.json` 保存列表步骤的中间输出，`index.json` 保存验证所用的清单。
- `out/<日报 run_id>/report.json` 保存 `run_id`、`parent_run_id` 和 `total`。报告动作按父 ID 取对应清单。
- `out/actions.jsonl` 每行记录一次脚本动作入口。Rook 将动作上下文与回执保存在 `data/runs/<run_id>/<attempt>/`，将运行和触发去重键持久化在 `data/state.json`。

每个动作单独启动一次脚本。[action.mjs](action.mjs) 从环境变量 `CAMPUS_SENTRY_CONTEXT` 指向的文件读取 JSON，根据 `action` 执行对应操作，并在退出前向 `result_path` 原子写入 UTF-8 JSON 回执（最大 64 KiB）。仅以退出码 0 结束、没有回执时，Rook 会判定动作失败。

回执中的 `schema`、`run_id`、`attempt`、`instance_id`、`action` 必须照抄当前动作的上下文。`status` 可选 `ok`、`fail`、`needs_human`，前置检查还可以返回 `skip`。下例是一份验证成功的回执。

```json
{
  "schema": 1,
  "run_id": "r1",
  "attempt": 1,
  "instance_id": "inventory-instance",
  "action": "verify_index",
  "status": "ok",
  "code": "index_matches",
  "summary": "清单包含 24 项"
}
```

运行真实 Node 和 HTTP 集成测试时，测试会自行创建临时目录及本地端口。

```powershell
cargo test --manifest-path src-tauri/Cargo.toml --lib engine::jobs::tests::chain -- --nocapture
```
