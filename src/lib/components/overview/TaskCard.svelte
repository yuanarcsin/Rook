<script lang="ts">
  import type { TaskSnapshot } from "$lib/api";
  import { app } from "$lib/state/app.svelte";
  import { openPanel } from "$lib/services/tasks";
  import { clockTime, engineLabel, entryPoint } from "$lib/utils/console";
  import { formatCountdown, formatWhen } from "$lib/utils/format";
  import { displayStatus, displayStatusLabel, errorMessage, pausedReasonLabel,
    runOutcomeLabel, runPhaseLabel, statusTone, waitingText } from "$lib/utils/task-utils";
  import ScriptIcon from "../ui/ScriptIcon.svelte";
  import Icon from "../ui/Icon.svelte";
  import TaskControls from "../tasks/TaskControls.svelte";
  import OutputPreview from "./OutputPreview.svelte";

  let { task, now, expanded, onexpand }: {
    task: TaskSnapshot; now: number; expanded: boolean; onexpand: (open: boolean) => void;
  } = $props();
  let engine = $derived(engineLabel(task));
  let name = $derived(task.name || task.id);
  let status = $derived(displayStatus(task));
  let tone = $derived(statusTone(status));
  let runtime = $derived(task.runtime);
  let supervisor = $derived(task.supervisor);
  let started = $derived(task.run?.startedAt ?? runtime?.startedAt);
  let counting = $derived(started != null && status === "running");
  let panelBusy = $state(false);
  let panelError = $state("");
  let preview = $state<HTMLElement>();
  let detail = $derived.by(() => {
    if (!task.valid) return task.issues[0]?.message || "检查配置";
    if (supervisor.needsHuman.active) return supervisor.needsHuman.message || "请检查脚本";
    if (task.waitingReady && task.requiresReady) {
      const dep = app.tasks.find(t => t.id === task.requiresReady);
      return "等待 " + (dep?.name || task.requiresReady);
    }
    if (status === "backoff" && supervisor.nextRetryAt != null) {
      return supervisor.nextRetryAt <= now ? "即将重试" : formatCountdown(supervisor.nextRetryAt, now) + " 后重试";
    }
    if (supervisor.pausedReason) return pausedReasonLabel(supervisor.pausedReason);
    if (counting && started != null) return clockTime(started, now);
    if (task.run) {
      const run = task.run;
      if (run.close) return run.close.message || "上次" + runOutcomeLabel[run.close.outcome];
      return waitingText(run, now) || run.statusMessage || runPhaseLabel[run.phase];
    }
    if (task.schedule.enabled && task.schedule.nextStartAt && task.enabled) return formatWhen(task.schedule.nextStartAt, now);
    if (runtime?.exitReason === "user_stop") return "手动停止";
    if (runtime?.exitCode != null) return runtime.exitCode === 0 ? "上次成功" : "退出码 " + runtime.exitCode;
    return runtime?.lastError?.message ?? "";
  });
  let label = $derived(status === "needs_human" ? "待处理" : displayStatusLabel[status] ?? status);
  let error = $derived(app.taskErrors[task.id] || panelError);

  async function launchPanel() {
    panelError = "";
    panelBusy = true;
    try { await openPanel(task.id); }
    catch (failure) { panelError = errorMessage(failure); }
    finally { panelBusy = false; }
  }

  $effect(() => {
    if (expanded && preview) preview.scrollIntoView({ block: "nearest" });
  });
</script>

<article class:expanded>
  <div class="task-line">
    <button type="button" class="identity" title={"查看 " + name + " · " + task.id} onclick={() => app.openTask(task.id)}>
      <ScriptIcon {engine}/>
      <span class="names">
        <strong class="truncate">{name}</strong>
        <span class="filename truncate">{entryPoint(task)}</span>
      </span>
      {#if supervisor.restartPending || task.plugin?.updateAvailable}
        <span title={supervisor.restartPending ? "重启后应用更改" : "插件有更新"} class="tone-warn"><Icon name="info" size={16} /></span>
      {/if}
    </button>
    <div class={"state tone-" + tone}>
      {#key status}
        {#if status === "running"}
          <span class="levels" aria-hidden="true"><b></b><b></b><b></b><b></b></span>
        {:else}
          <i></i>
        {/if}
      {/key}
      <span>{label}</span>
    </div>
    <span class="detail truncate" class:counting title={counting && runtime?.pid ? "PID " + runtime.pid : detail}>
      {detail}
    </span>
    <div class="tools">
      {#if task.panelUrl}
        <button type="button" class="icon-btn panel" title="打开脚本面板" aria-label={"打开 " + name + " 面板"} disabled={panelBusy} onclick={launchPanel}>
          <Icon name="external" size={17} />
        </button>
      {/if}
      <button type="button" class="icon-btn output-toggle" aria-label={"查看 " + name + " 输出"} title={expanded ? "收起输出" : "查看输出"}
        disabled={!task.valid} aria-expanded={expanded} onclick={() => onexpand(!expanded)}>
        <Icon name="terminal" size={19} />
      </button>
      <TaskControls {task} compact onrun={() => onexpand(true)} />
    </div>
  </div>
  {#if error}<p class="field-error" role="alert">{error}</p>{/if}
  {#if expanded && task.valid}
    <div class="preview" bind:this={preview}>
      <OutputPreview {task} onclose={() => onexpand(false)} />
    </div>
  {/if}
</article>

<style>
  .task-line {
    display: grid; grid-template-columns: var(--columns); align-items: center;
    min-height: 72px; gap: var(--column-gap); padding-inline: 12px;
    border-radius: 10px; transition: background var(--dur-fast);
  }
  .task-line:hover, .task-line:focus-within { background: var(--card-inset); }
  .identity {
    background: transparent; border: 0; display: flex; align-items: center; gap: 13px;
    min-width: 0; cursor: pointer; text-align: left; color: var(--ink); padding: 10px 0;
  }
  .identity:hover strong { color: var(--primary); }
  .names { display: grid; min-width: 0; gap: 2px; }
  .names strong { font-size: 15px; font-weight: 600; line-height: 22px; }
  .filename { color: var(--ink-faint); font: 12px/17px var(--sans); letter-spacing: .01em; }
  .state { display: flex; align-items: center; gap: 9px; font-weight: 500; font-size: 13px; white-space: nowrap; }
  .state i { width: 7px; height: 7px; border-radius: 50%; background: currentColor; animation: appear .4s var(--ease); }
  .state.tone-muted i { background: var(--line-strong); }
  .levels { display: inline-flex; align-items: center; gap: 2px; }
  .levels b { width: 2px; height: 9px; background: currentColor; border-radius: 3px; }
  .levels b:nth-child(2) { height: 16px; animation-delay: -.7s; }
  .levels b:nth-child(3) { height: 12px; animation-delay: -.4s; }
  .levels b:nth-child(4) { height: 7px; animation-delay: -.2s; }
  .task-line:is(:hover,:focus-within) b, .expanded .levels b { animation-name: pulse; animation-iteration-count: infinite; animation-duration: 1.2s; }
  @keyframes pulse { 0%,100% { scale: 1 .6; } 45% { scale: 1 1.12; } }
  .state i { margin: 0 3px 0 4px; }
  .detail { color: var(--ink-muted); font-size: 13px; }
  .counting { font: 14px var(--sans); font-variant-numeric: tabular-nums; letter-spacing: .02em; }
  .tools { display: flex; align-items: center; justify-content: flex-end; gap: 3px; }
  .tools .icon-btn { width: 32px; height: 32px; color: var(--ink-faint); }
  .tools .icon-btn:hover, .tools .icon-btn[aria-expanded=true] { color: var(--primary); background: var(--primary-soft); }
  .preview { margin-top: 2px; scroll-margin-bottom: 12px; }
  .preview :global(.output) { margin-bottom: 10px; }
  .field-error { margin: 0 12px 10px; overflow-wrap: anywhere; }
  @keyframes appear { from { transform: scale(.6); opacity: .3; } }
  @media (max-width: 1000px) {
    .task-line { padding-inline: 5px; }
    .identity { gap: 8px; }
    .tools .panel { display: none; }
  }
  @container (max-width: 640px) {
    .detail { display: none; }
    .tools .panel { display: none; }
  }
  @container (max-width: 480px) {
    .tools { gap: 0; }
    .task-line { padding-inline: 2px; }
  }
</style>
