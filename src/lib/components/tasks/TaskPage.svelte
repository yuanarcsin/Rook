<script lang="ts">
  // 脚本页：每个被监督的脚本自己的“工作区”。
  // 状态和常用操作始终排在输出之前。
  import { type TaskSnapshot } from "$lib/api";
  import { app } from "$lib/state/app.svelte";
  import { openPanel, syncTaskFromManifest } from "$lib/services/tasks";
  import {
    canRun,
    displayStatus,
    displayStatusLabel,
    errorMessage,
    formatBytes,
    nightPolicyLabel,
    pausedReasonLabel,
    runCloseText,
    runOutcomeLabel,
    runPhaseLabel,
    runTriggerLabel,
    statusTone,
    waitingText,
  } from "$lib/utils/task-utils";
  import {
    formatCountdown,
    formatElapsed,
    formatTimestamp,
    shortId,
  } from "$lib/utils/format";
  import GlobalBanners from "../shell/GlobalBanners.svelte";
  import TaskControls from "./TaskControls.svelte";
  import OutputPreview from "../overview/OutputPreview.svelte";
  import Icon from "../ui/Icon.svelte";
  import StatusPill from "../ui/StatusPill.svelte";
  import ScheduleEditor from "./ScheduleEditor.svelte";

  let { task }: { task: TaskSnapshot } = $props();

  let now = $state(Date.now());
  let syncing = $state(false);
  let panelBusy = $state(false);
  let panelError = $state<string | null>(null);
  let syncError = $state<string | null>(null);
  let syncNotice = $state<string | null>(null);

  $effect(() => {
    const timer = setInterval(() => {
      now = Date.now();
    }, 1000);
    return () => clearInterval(timer);
  });

  const healthTypeLabel: Record<string, string> = {
    process: "进程存活",
    http: "HTTP 探测",
    heartbeat: "脚本心跳",
  };
  const exitReasonLabel: Record<string, string> = {
    natural: "正常退出",
    user_stop: "用户停止",
  };
  const runtimeStageLabel: Record<string, string> = {
    port_check: "端口检查",
    spawn: "启动进程",
    logs: "日志",
    watch: "进程监控",
    stop: "停止",
    invalid_state: "状态异常",
  };
  const stopMethodLabel: Record<string, string> = {
    graceful: "优雅停止",
    terminate: "立即终止",
  };

  let isJob = $derived(task.kind === "job");
  let run = $derived(task.run);
  function taskName(taskId: string | null): string | null {
    return app.tasks.find((entry) => entry.id === taskId)?.name || taskId;
  }
  let runtime = $derived(task.runtime);
  let supervisor = $derived(task.supervisor);
  let human = $derived(supervisor.needsHuman);
  let status = $derived(displayStatus(task));
  let tone = $derived(statusTone(status));


  let lead = $derived.by(() => {
    if (isJob) {
      if (!task.valid) return "配置有误，暂时无法运行";
      if (run?.statusMessage) return run.statusMessage;
      if (run?.waitingReason) return waitingText(run, now);
      if (run?.close) return run.close.message ?? runCloseText(run.close.reason);
      if (run) return runPhaseLabel[run.phase];
      return task.enabled ? "尚未运行" : "已禁用";
    }
    if (human.active || supervisor.pausedReason || !task.valid) return "";
    if (status === "backoff" && supervisor.nextRetryAt !== null) {
      return formatCountdown(supervisor.nextRetryAt, now) + " 后重试 · 连续失败 " + supervisor.consecutiveFailures;
    }
    if (status === "running") {
      const pid = runtime?.pid !== null && runtime?.pid !== undefined ? " · PID " + runtime.pid : "";
      return "已运行 " + formatElapsed(runtime?.startedAt, now) + pid;
    }
    if (status === "starting") {
      return "正在启动，等待健康检查…";
    }
    if (status === "stopping") {
      return "正在等待进程退出…";
    }
    if (status === "disabled") {
      return "已禁用：启用后才会被监督";
    }
    if (runtime?.exitCode !== null && runtime?.exitCode !== undefined) {
      if (runtime.exitReason === "user_stop") {
        return "上次手动停止";
      }
      const outcome =
        runtime.exitCode === 0 ? "上次运行成功" : "上次运行失败（退出码 " + runtime.exitCode + "）";
      return outcome;
    }
    return "尚未启动";
  });

  function actionStatus(action: string): string {
    const result = run?.actionResults.find((item) => item.action === action);
    if (result) return runOutcomeLabel[result.outcome];
    if (run?.currentAction === action) return "当前阶段";
    if (run?.close?.failedAction === action) return runOutcomeLabel[run.close.outcome];
    if (run?.stepsDone.includes(action)) return "成功";
    return run?.close ? "无动作记录" : "待执行";
  }

  async function sync() {
    if (syncing) return;
    syncing = true;
    syncError = null;
    syncNotice = null;
    try {
      syncNotice = await syncTaskFromManifest(task.id);
    } catch (error) {
      const detail = error as { stage?: string } | null;
      syncError =
        detail && detail.stage === "conflict"
          ? "配置已被外部修改，未写入。请刷新后重试。"
          : errorMessage(error);
    } finally {
      syncing = false;
    }
  }

  async function openConsole() {
    if (!task.panelUrl || panelBusy) return;
    panelBusy = true;
    panelError = null;
    try {
      await openPanel(task.id);
    } catch (failure) {
      panelError = errorMessage(failure);
    } finally {
      panelBusy = false;
    }
  }
</script>

<div class="page">
  <nav class="crumbs" aria-label="位置">
    <button type="button" class="btn-link crumb-back" onclick={() => app.setView("console")}>
      <Icon name="arrow-left" size={14} />
      控制台
    </button>
    <span class="crumb-sep">/</span>
    <code class="crumb-id">{task.id}</code>
  </nav>

  <header class="task-hero">
    <div class="task-hero-text">
      <div class="task-title-row">
        <h1 class="page-title">{task.name || task.id}</h1>
        <StatusPill {status} {tone} />
      </div>
      {#if lead}<p class="page-lead">{lead}</p>{/if}
    </div>
    <div class="head-actions">
      <TaskControls {task} />
      {#if task.panelUrl}
        <button type="button" class="btn btn-ghost" onclick={() => void openConsole()} disabled={panelBusy}>
          {panelBusy ? "打开中…" : "打开面板"}
        </button>
      {/if}
      <button
        type="button"
        class="btn btn-ghost"
        onclick={() => app.openEditTask(task.id)}
        disabled={app.editor.open}
      >
        编辑
      </button>
    </div>
  </header>

  <GlobalBanners />

  {#if panelError}
    <p class="field-error" role="alert">打开控制台失败：{panelError}</p>
  {/if}
  {#if app.taskErrors[task.id]}
    <p class="field-error" role="alert">{app.taskErrors[task.id]}</p>
  {/if}

  {#if !task.valid}
    <div class="callout callout-danger">
      <div class="callout-title">配置有误，无法启动</div>
      <p>修正下方的问题后再启动；正在运行的实例不受影响。</p>
    </div>
  {:else if isJob && human.active}
    <div class="callout callout-warn">
      <div class="callout-title">需要人工处理</div>
      <p>处理后可选择「重试这次」。</p>
    </div>
  {:else if !isJob && human.active}
    <div class="callout callout-warn">
      <div class="callout-title">等待人工处理{human.message ? "：" + human.message : ""}</div>
      <p>
        自动重启已暂停{canRun(task, "restart") ? "；脚本恢复后会自动继续监督，也可以点「重启」立即重试" : "；脚本恢复后会自动继续监督"}。
        {#if task.schedule.enabled}窗口结束仍会停止该实例。{/if}
      </p>
    </div>
  {:else if !isJob && supervisor.pausedReason}
    <div class="callout callout-danger">
      <div class="callout-title">已暂停 · {pausedReasonLabel(supervisor.pausedReason)}</div>
      <p>自动重启已关闭。查看日志确认原因后，可以手动启动。</p>
    </div>
  {/if}
  {#if task.waitingReady && task.requiresReady}
    <p class="detail-note" role="status">等待 {taskName(task.requiresReady)} 确认就绪后启动。</p>
  {/if}

  {#if task.valid}<OutputPreview {task} />{/if}
  <div class="detail-grid">
    <div class="detail-main">
      {#if isJob || task.requiresReady}
        <section class="card card-pad">
          <div class="card-head-row">
            <h2 class="card-title">{isJob ? "触发与动作" : "启动依赖"}</h2>
            <button type="button" class="btn-link" onclick={() => app.openWorkflow(task.id)}>编辑编排</button>
          </div>
          <dl class="kv">
            {#if isJob}
              <dt>触发方式</dt>
              <dd>{runTriggerLabel[task.trigger.kind]}{#if task.trigger.task} · {taskName(task.trigger.task)}{/if}{#if task.trigger.event} · <code>{task.trigger.event}</code>{/if}</dd>
            {/if}
            {#if task.requiresReady}
              <dt>服务就绪条件</dt>
              <dd>{taskName(task.requiresReady)}</dd>
            {/if}
            {#if task.job}
              <dt>前置检查</dt>
              <dd><code>{task.job.precheck}</code> · {actionStatus(task.job.precheck)}</dd>
              <dt>执行步骤</dt>
              <dd>
                <ol>
                  {#each task.job.steps as action, index (index)}
                    <li><code>{action}</code> · {actionStatus(action)}</li>
                  {/each}
                </ol>
              </dd>
              <dt>结果验证</dt>
              <dd><code>{task.job.verify}</code> · {actionStatus(task.job.verify)}</dd>
            {/if}
          </dl>
        </section>
      {/if}
      <section class="card card-pad">
        <div class="card-head-row">
          <h2 class="card-title">配置</h2>
          {#if !isJob && !task.requiresReady}
            <button type="button" class="btn-link" onclick={() => app.openWorkflow(task.id)}>编辑编排</button>
          {/if}
        </div>
        <dl class="kv">
          <dt>命令</dt>
          <dd><code class="path-text">{task.command}{task.args.length ? " " + task.args.join(" ") : ""}</code></dd>
          <dt>工作目录</dt>
          <dd><code class="path-text">{task.workingDir}</code></dd>
          <dt>夜间策略</dt>
          <dd>{nightPolicyLabel[task.nightPolicy]}</dd>
          {#if !isJob}
            <dt>运行方式</dt>
            <dd>{task.restartMode === "never" ? "运行一次" : task.restartMode === "always" ? "常驻 · 退出后重启" : "常驻 · 异常退出后重启"}</dd>
            <dt>健康检查</dt>
            <dd>
              <span title={task.healthType}>{healthTypeLabel[task.healthType] ?? task.healthType}</span>
              {#if task.ports.length}<span>· 端口 {task.ports.join(", ")}</span>{/if}
            </dd>
          {/if}
          {#if task.panelUrl}
            <dt>脚本面板</dt>
            <dd><code class="path-text">{task.panelUrl}</code></dd>
          {/if}
          {#if !isJob && task.autoStart}<dt>启动条件</dt><dd>随应用启动</dd>{/if}
          {#if !task.notify}<dt>通知</dt><dd>已关闭</dd>{/if}
        </dl>
        {#if task.elevated}
          <div class="callout callout-warn">
            <div class="callout-title">提权未实现</div>
            <p>该配置不会改变实际权限，脚本仍以普通权限运行。</p>
          </div>
        {/if}
        {#if task.issues.length > 0}
          <ul class="issue-list">
            {#each task.issues as issue, index (index)}
              <li class={issue.severity}>
                <code>{issue.path}</code>
                <span>{issue.message}</span>
                {#if issue.line !== null}<span>第 {issue.line} 行</span>{/if}
              </li>
            {/each}
          </ul>
        {/if}
      </section>

      {#if !isJob}
        <section class="card card-pad">
          <details class="details-block inline-card">
            <summary>
              技术细节
              <span class="chevron"><Icon name="chevron" size={14} /></span>
            </summary>
            <div class="details-body">
              <dl class="kv">
                <dt>实例 ID</dt>
                <dd>{#if runtime?.instanceId}<code title={runtime.instanceId}>{shortId(runtime.instanceId)}</code>{:else}—{/if}</dd>
                <dt>上次退出</dt>
                <dd>
                  退出码 {runtime?.exitCode ?? "—"}
                  {#if runtime?.exitReason}· {exitReasonLabel[runtime.exitReason] ?? runtime.exitReason}{/if}
                </dd>
                <dt>强制终止</dt>
                <dd>{runtime ? (runtime.forcedKill ? "是" : "否") : "—"}</dd>
                <dt>停止方式</dt>
                <dd>
                  {stopMethodLabel[task.stop.method] ?? task.stop.method}
                  {#if task.stop.method === "graceful"}· 宽限 {Math.round(task.stop.graceMs / 1000)} 秒{/if}
                  · 预算 {Math.round(task.stop.timeoutMs / 1000)} 秒
                </dd>
                <dt>上次状态</dt>
                <dd>{supervisor.lastStatus ? displayStatusLabel[supervisor.lastStatus] ?? supervisor.lastStatus : "—"}</dd>
                <dt>上次错误</dt>
                <dd>
                  {#if runtime?.lastError}
                    <code title={runtime.lastError.stage}>{runtimeStageLabel[runtime.lastError.stage] ?? runtime.lastError.stage}</code>
                    {#if runtime.lastError.code !== null}<span>code {runtime.lastError.code}</span>{/if}
                    <span>{runtime.lastError.message}</span>
                  {:else}
                    —
                  {/if}
                </dd>
                <dt>日志文件</dt>
                <dd>{#if runtime?.logPath}<code class="path-text">{runtime.logPath}</code>{:else}—{/if}</dd>
                <dt>插件清单</dt>
                <dd>{#if task.plugin}<code class="path-text">{task.plugin.manifestPath}</code>{:else}—{/if}</dd>
                <dt>日志统计</dt>
                <dd>
                  {#if runtime}
                    写入 {formatBytes(runtime.logStats.writtenBytes)} · 读取 {formatBytes(runtime.logStats.readBytes)}
                    · 丢弃 {formatBytes(runtime.logStats.droppedBytes)} · 轮转 {runtime.logStats.rotations}
                    · 队列丢弃 {runtime.logStats.queueDrops} · IO 错误 {runtime.logStats.ioErrors}
                  {:else}
                    —
                  {/if}
                </dd>
              </dl>
            </div>
          </details>
        </section>
      {/if}
    </div>

    <aside class="detail-side">
      <section class="card card-pad">
        <ScheduleEditor taskId={task.id} initial={task.schedule} job={isJob} />
      </section>
      {#if isJob}
        <section class="card card-pad">
          <h2 class="card-title">运行详情</h2>
          {#if run}
            <dl class="kv">
              <dt>运行</dt>
              <dd><code>{run.runId}</code> · 第 {run.attempt} 次尝试</dd>
              <dt>触发</dt>
              <dd>{runTriggerLabel[run.trigger.kind]}{#if run.trigger.task} · {taskName(run.trigger.task)}{/if}</dd>
              {#if run.trigger.receiptId && run.trigger.task}
                {@const source = run.trigger.task}
                <dt>成功回执</dt>
                <dd>
                  <code>{run.trigger.event} · {run.trigger.receiptId}</code>
                  {#if run.trigger.receiptAt !== null}<span>{formatTimestamp(run.trigger.receiptAt)}</span>{/if}
                  <button type="button" class="btn-link" onclick={() => app.openRunEvents(run.runId)}>查看回执记录</button>
                  <button type="button" class="btn-link" onclick={() => app.openTask(source)}>来源脚本</button>
                </dd>
              {/if}
              {#if run.parentRunId}
                {@const parent = run.parentRunId}
                <dt>父运行</dt>
                <dd><button type="button" class="btn-link" onclick={() => app.openRunEvents(parent)}><code>{parent}</code></button></dd>
              {/if}
              <dt>阶段</dt>
              <dd>{runPhaseLabel[run.phase]}</dd>
              {#if run.currentAction}
                <dt>当前动作</dt>
                <dd><code>{run.currentAction}</code></dd>
              {/if}
              {#if run.close}
                <dt>结束</dt>
                <dd>{runOutcomeLabel[run.close.outcome]} · {formatTimestamp(run.close.closedAt)}</dd>
                {#if run.close.failedAction}
                  <dt>最后动作</dt>
                  <dd><code>{run.close.failedAction}</code></dd>
                {/if}
                <dt>原因</dt>
                <dd title={run.close.reason}>{runCloseText(run.close.reason)}{#if run.close.failureStage} · <code>{run.close.failureStage}</code>{/if}</dd>
                {#if run.close.code}
                  <dt>回执代码</dt>
                  <dd><code>{run.close.code}</code></dd>
                {/if}
                {#if run.close.exitCode !== null}
                  <dt>退出码</dt>
                  <dd>{run.close.exitCode}</dd>
                {/if}
                {#if run.close.message}
                  <dt>说明</dt>
                  <dd>{run.close.message}</dd>
                {/if}
              {:else if run.waitingReason}
                <dt>等待原因</dt>
                <dd>{waitingText(run, now)}</dd>
                {#if run.deadlineAt !== null}
                  <dt>最迟开始</dt>
                  <dd>{formatTimestamp(run.deadlineAt)}</dd>
                {/if}
              {/if}
            </dl>
            <h3 class="detail-section-title">本次时间线</h3>
            <ol class="run-timeline">
              <li>{formatTimestamp(run.createdAt)} · 排队 · 已受理</li>
              {#each run.actionResults as result, index (index)}
                <li>
                  {formatTimestamp(result.at)} · {runPhaseLabel[result.phase]} ·
                  <code>{result.action}</code> · {runOutcomeLabel[result.outcome]}
                  {#if result.summary}<div>{result.summary}</div>{/if}
                </li>
              {/each}
              {#if run.close}
                <li>{formatTimestamp(run.close.closedAt)} · 已结束 · {runOutcomeLabel[run.close.outcome]}</li>
              {:else if run.currentAction}
                <li>
                  {formatTimestamp(run.actionResults.at(-1)?.at ?? run.startedAt)} ·
                  {runPhaseLabel[run.phase]} · <code>{run.currentAction}</code> · 当前阶段
                </li>
              {/if}
            </ol>
          {:else}
              <p>尚未运行</p>
            {/if}
          </section>
      {:else}
        <section class="card card-pad">
          <div class="card-head-row">
            <h2 class="card-title">运行记录</h2>
            {#if supervisor.restartPending}<span class="tag tag-warn">配置待重启生效</span>{/if}
          </div>
          <dl class="kv">
            <dt>启动次数</dt>
            <dd>{supervisor.totalStarts}</dd>
            {#if supervisor.totalRestarts}
              <dt>重启次数</dt>
              <dd>{supervisor.totalRestarts}</dd>
            {/if}
            {#if supervisor.consecutiveFailures && status !== "backoff"}
              <dt>连续失败</dt>
              <dd>{supervisor.consecutiveFailures}</dd>
            {/if}
            {#if runtime?.startedAt != null}
              <dt>最近启动</dt>
              <dd>{formatTimestamp(runtime.startedAt)}</dd>
            {/if}
          </dl>
        </section>

      {/if}
      {#if task.plugin}
        {@const plugin = task.plugin}
        <section class="card card-pad">
          <div class="card-head-row">
            <h2 class="card-title">插件</h2>
            {#if plugin.updateAvailable}<span class="tag tag-warn">清单有更新</span>{/if}
          </div>
          <dl class="kv">
            <dt>id / 版本</dt>
            <dd><code>{plugin.id}</code><span>{plugin.version ?? "—"}</span></dd>
          </dl>
          <div class="card-actions">
            <button
              type="button"
              class="btn btn-sm btn-secondary"
              title="只更新清单拥有的字段，保留启用/自启动/通知等偏好"
              onclick={() => void sync()}
              disabled={syncing}
            >
              {syncing ? "同步中…" : "从清单同步"}
            </button>
          </div>
          {#if syncNotice}<p class="detail-note">{syncNotice}</p>{/if}
          {#if syncError}<p class="field-error" role="alert">{syncError}</p>{/if}
        </section>
      {/if}

      {#if isJob && run}
        <button type="button" class="btn btn-secondary" onclick={() => run && app.openRunEvents(run.runId)}>
          查看本次事件
        </button>
      {/if}
    </aside>
  </div>
</div>

<style>
  .run-timeline {
    padding-inline-start: 1.25rem;
    overflow-wrap: anywhere;
  }

  .run-timeline li + li {
    margin-block-start: 0.5rem;
  }
</style>
