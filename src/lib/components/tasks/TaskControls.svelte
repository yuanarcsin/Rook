<script lang="ts">
  import type { TaskSnapshot } from "$lib/api";
  import { app } from "$lib/state/app.svelte";
  import { runTaskAction, type JobAction } from "$lib/services/tasks";
  import { taskActionLabel, type TaskAction } from "$lib/utils/task-utils";
  import ConfirmDialog from "../ui/ConfirmDialog.svelte";
  import Icon from "../ui/Icon.svelte";

  let { task, compact = false, onrun }: {
    task: TaskSnapshot; compact?: boolean; onrun?: () => void;
  } = $props();

  type Action = TaskAction | JobAction;
  const labels: Record<Action, string> = {
    ...taskActionLabel, run: "运行", runNow: "立即运行", retry: "重试", cancel: "取消",
  };
  function labelFor(action: Action) {
    if (action === "start" && task.restartMode === "never") return "运行";
    if (action === "stop" && task.displayStatus === "backoff") return "停止重试";
    return labels[action];
  }
  const order: Action[] = ["stop", "start", "restart", "retry", "runNow", "run", "cancel"];
  let name = $derived(task.name || task.id);
  let busy = $derived(app.isTaskBusy(task.id));
  let actions = $derived(order.filter((key) => {
    if (!task.allowedActions[key]) return false;
    // 停止后「启动」与「重启」重复，但要保留从退避和暂停中手动恢复的入口。
    if (key === "restart" && task.allowedActions.start && !task.supervisor.needsHuman.active) return false;
    return true;
  }));
  let pending = $state<{ action: Action; instance: string | null; revision: string } | null>(null);
  let instance = $derived(task.run ? task.run.runId + '/' + task.run.attempt : task.runtime?.instanceId ?? null);
  let revision = $derived(app.snapshot?.configRevision ?? "");
  let stale = $derived(pending && (pending.instance !== instance || pending.revision !== revision ||
    !task.allowedActions[pending.action]));
  let confirmation = $derived.by(() => {
    if (stale) return "脚本状态或配置已变化，请关闭后重新选择操作。";
    if (pending?.action === "cancel") return "将取消「" + name + "」本次运行，已完成的步骤不会回滚。";
    const stop = task.stop.method === "terminate" ? "将立即结束整个进程树。" :
      "将等待脚本自行退出，超过 " + task.stop.graceMs / 1000 + " 秒后强制结束。";
    if (pending?.action === "restart") return "「" + name + "」会短暂离线，随后重新启动。" + stop;
    return "停止「" + name + "」。" + stop + (task.schedule.enabled ? "下个运行时段仍会自动启动。" : "");
  });

  function perform(action: Action) {
    if (busy || !task.allowedActions[action]) return;
    if (action !== "stop" && action !== "cancel") onrun?.();
    void runTaskAction(task, action);
  }

  function request(action: Action) {
    if (action === "cancel" || ((action === "stop" || action === "restart") && task.runtime?.status === "running")) {
      pending = { action, instance, revision };
    } else perform(action);
  }
</script>

<div class="controls" class:compact aria-busy={busy}>
  {#each actions as action, index (action)}
    {@const destructive = action === "stop" || action === "cancel"}
    {@const label = labelFor(action)}
    <button
      type="button" class="btn" class:danger={destructive} class:main={index === 0}
      aria-label={label + " " + name} title={label + " " + name}
      disabled={busy} onclick={() => request(action)}
    >
      <Icon name={destructive ? "stop" : action === "restart" || action === "retry" ? "refresh" : "play"} size={16} />
      {#if !compact || index === 0}<span>{busy && index === 0 ? "处理中" : label}</span>{/if}
    </button>
  {:else}
    <button type="button" class="btn btn-ghost" onclick={() => app.openTask(task.id)} disabled={!compact}>
      {busy ? "处理中…" : "详情"}
    </button>
  {/each}
</div>

{#if pending}
  <ConfirmDialog
    title={labels[pending.action] + (pending.action === "cancel" ? "本次运行" : "脚本")}
    message={confirmation} confirmLabel={stale ? "关闭" : labels[pending.action]} busy={busy}
    tone={pending.action === "restart" ? "normal" : "danger"}
    onconfirm={() => {
      if (pending && !stale) perform(pending.action);
      pending = null;
    }}
    oncancel={() => (pending = null)}
  />
{/if}

<style>
  .controls { display: flex; align-items: center; gap: 6px; }
  .btn { color: var(--ink-muted); }
  .btn:hover:enabled { color: var(--ink); background: var(--surface-2); }
  .btn.main { color: var(--primary); background: var(--primary-soft); }
  .btn.main:hover:enabled { color: var(--on-primary); background: var(--primary); }
  .btn.danger { color: var(--ink-muted); background: var(--surface-2); }
  .btn.danger:hover:enabled { color: var(--danger); background: var(--danger-soft); }
  .compact { gap: 3px; flex-direction: row-reverse; }
  .compact .btn { font-size: 13px; min-height: 32px; padding-inline: 8px; }
  .compact .main { min-width: 74px; gap: 4px; border-radius: 10px; }
  .compact .btn:not(.main) { width: 32px; }
  .compact { min-width: 109px; }
  .compact .btn:only-child:not(.main) { width: auto; }
  .controls[aria-busy=true] { opacity: .65; }
  @media (max-width: 780px) {
    .compact { min-width: 71px; }
    .compact .btn.main { min-width: 36px; }
    .compact .main span { display: none; }
  }
</style>
