<script lang="ts">
  import { app } from "$lib/state/app.svelte";
  import { LogViewState } from "$lib/state/log-view.svelte";
  import GlobalBanners from "../shell/GlobalBanners.svelte";
  import PageHeader from "../shell/PageHeader.svelte";
  import EmptyState from "../ui/EmptyState.svelte";
  import EventLogPanel from "./EventLogPanel.svelte";
  import TaskLogPanel from "./TaskLogPanel.svelte";

  const log = new LogViewState();

  // 侧栏、通知与页内选择器共用一个选择，任务删除后回退到首项。
  $effect(() => {
    if (!app.tasks.some((task) => task.id === app.logTaskId)) {
      app.logTaskId = app.tasks[0]?.id ?? null;
    }
    log.selectTask(app.logTaskId);
  });
</script>

{#snippet actions()}
  <div class="segmented" role="group" aria-label="日志类型">
    <button type="button" aria-pressed={app.logSegment === "task"} onclick={() => (app.logSegment = "task")}>
      脚本日志
    </button>
    <button type="button" aria-pressed={app.logSegment === "event"} onclick={() => (app.logSegment = "event")}>
      应用事件
    </button>
  </div>
{/snippet}

<div class="page page-fill">
  <PageHeader title="日志" icon="logs" {actions} />
  <GlobalBanners />
  {#if app.logSegment === "task" && app.tasks.length === 0}
    <EmptyState title="还没有脚本" text="添加脚本后，就能在这里查看运行输出。">
      {#snippet actions()}
        <button type="button" class="btn btn-primary" onclick={() => app.openNewTask()}>新建脚本</button>
        <button type="button" class="btn btn-ghost" onclick={() => app.openImport()}>导入清单</button>
      {/snippet}
    </EmptyState>
  {:else}
    <div class="logs-layout">
      {#if app.logSegment === "task"}
        <TaskLogPanel {log} />
      {:else}
        <EventLogPanel />
      {/if}
    </div>
  {/if}
</div>

<style>
  .logs-layout {
    margin-top: 0;
    min-height: 290px;
    container-type: inline-size;
  }
</style>
