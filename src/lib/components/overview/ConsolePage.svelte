<script lang="ts">
  import { onMount } from "svelte";
  import type { TaskSnapshot } from "$lib/api";
  import { app } from "$lib/state/app.svelte";
  import { isMockMode } from "$lib/backend";
  import { moveTask, runBatch } from "$lib/services/tasks";
  import { errorMessage } from "$lib/utils/task-utils";
  import { inGroup, matchesTask, type ConsoleFilter } from "$lib/utils/console";
  import { hasModal } from "$lib/utils/modal-stack";
  import GlobalBanners from "../shell/GlobalBanners.svelte";
  import PageHeader from "../shell/PageHeader.svelte";
  import ConfirmDialog from "../ui/ConfirmDialog.svelte";
  import Icon from "../ui/Icon.svelte";
  import Menu, { type MenuItem } from "../ui/Menu.svelte";
  import Overlay from "../ui/Overlay.svelte";
  import TaskCard from "./TaskCard.svelte";

  const groups = [
    ["all", "全部"], ["running", "运行中"], ["attention", "待处理"], ["idle", "已停止"]
  ] as const;
  let filter = $state<ConsoleFilter>("all");
  let query = $state("");
  let search = $state<HTMLInputElement>();
  let opened = $state<string | null>(null);
  let pendingBatch = $state.raw<{ kind: "start" | "stop"; targets: TaskSnapshot[]; revision: string } | null>(null);
  let batchBusy = $state(false);
  let batchReport = $state<string | null>(null);
  let reorderOpen = $state(false);
  let reorderBusy = $state(false);
  let reorderError = $state<string | null>(null);
  let now = $state(Date.now());
  let matching = $derived(app.tasks.filter(task => matchesTask(task, query)));
  let visible = $derived(matching.filter(task => inGroup(task, filter)));
  let night = $derived(app.snapshot?.night);
  let eligible = $derived.by(() => {
    const free = visible.filter(task => !app.isTaskBusy(task.id));
    return { start: free.filter(t => t.allowedActions.start), stop: free.filter(t => t.allowedActions.stop) };
  });

  onMount(() => {
    const timer = setInterval(() => { if (!document.hidden) now = Date.now(); }, 1000);
    return () => clearInterval(timer);
  });

  function shortcut(event: KeyboardEvent) {
    if (event.defaultPrevented || hasModal() || event.altKey || event.metaKey) return;
    if (event.ctrlKey && event.key.toLowerCase() === "f" && search) {
      event.preventDefault();
      search.focus();
      search.select();
    }
    if (event.key === "Escape" && document.activeElement === search) {
      if (query) query = "";
      else search?.blur();
    }
  }

  function promptBatch(kind: "start" | "stop") {
    pendingBatch = { kind, targets: eligible[kind], revision: app.snapshot?.configRevision ?? "" };
  }
  let bulkMenu = $derived<MenuItem[]>([
    { label: "导入插件清单", onselect: () => app.openImport() },
    { label: "调整顺序", disabled: app.tasks.length < 2, onselect: () => (reorderOpen = true) },
    { label: "批量启动 (" + eligible.start.length + ")", disabled: batchBusy || !eligible.start.length, onselect: () => promptBatch("start") },
    { label: "批量停止 (" + eligible.stop.length + ")", danger: true, disabled: batchBusy || !eligible.stop.length, onselect: () => promptBatch("stop") },
  ]);

  async function runPendingBatch() {
    if (!pendingBatch) return;
    const { kind, targets, revision } = pendingBatch;
    pendingBatch = null;
    if (revision !== app.snapshot?.configRevision) {
      batchReport = "配置已变化，请重新选择脚本。";
      return;
    }
    batchBusy = true;
    batchReport = null;
    try {
      batchReport = (await runBatch(kind, targets, revision)).message;
    } catch (failure) {
      batchReport = errorMessage(failure);
    } finally {
      batchBusy = false;
    }
  }

  async function move(from: number, to: number) {
    if (reorderBusy || to < 0 || to >= app.tasks.length) return;
    reorderBusy = true;
    reorderError = null;
    try {
      await moveTask(from, to);
    } catch (failure) {
      reorderError = errorMessage(failure);
    } finally {
      reorderBusy = false;
    }
  }
</script>

<svelte:window onkeydown={shortcut} />

{#snippet actions()}
  {#if night?.enabled && (night.mode === "night" || night.waitingJobs)}
    <button type="button" class="btn btn-ghost night" title="夜间设置" onclick={() => app.setView("settings")}>
      <Icon name="moon" size={16} />{night.waitingJobs ? night.waitingJobs + " 项等待中" : "夜间模式"}
    </button>
  {/if}
  <button type="button" class="btn btn-primary create" onclick={() => app.openNewTask()}
    title="新建脚本 (Ctrl+N)" disabled={app.editor.open || !!app.snapshot?.configError}>
    <Icon name="plus" size={17} stroke={2} /> 新建脚本
  </button>
  <Menu label="导入、排序和批量操作" items={bulkMenu} />
{/snippet}

<div class="page console">
  <PageHeader title="控制台" {actions} />
  <GlobalBanners />
  {#if !app.tasks.length && !app.snapshot?.configError}
    <div class="first-run">
      <div class="welcome" aria-hidden="true">
        <div class="halo"></div>
        <div class="halo outer"></div>
        <img src="/favicon.png" alt="" width="76" height="76"/>
      </div>
      <h2>从一个脚本开始</h2>
      <p>{isMockMode() ? "选择运行方式，预览命令与工作目录。" : "拖入脚本文件，或新建一条命令。"}</p>
      <div class="row">
        <button type="button" class="btn btn-secondary" onclick={() => app.openNewTask()}>添加脚本</button>
        <button type="button" class="btn btn-ghost" onclick={() => app.openImport()}>导入插件清单</button>
      </div>
    </div>
  {:else if app.tasks.length}
    <div class="bar">
      <div class="filters" role="group" aria-label="按状态筛选">
        {#each groups as [key, label]}
          {@const count = matching.filter(task => inGroup(task, key)).length}
          <button type="button" aria-pressed={filter === key} onclick={() => (filter = key)}>
            {label}{#if count}<span>{count}</span>{/if}
          </button>
        {/each}
      </div>
      <label class="search">
        <Icon name="search" size={18}/>
        <input type="search" aria-label="搜索脚本" placeholder="搜索脚本" bind:this={search} bind:value={query}/>
        {#if !query}<kbd>Ctrl F</kbd>{/if}
      </label>
    </div>
    {#if batchBusy || batchReport}
      <div class="report" role="status">
        {batchBusy ? "正在处理…" : batchReport}
        {#if !batchBusy}
          <button type="button" class="icon-btn tiny" aria-label="关闭批量结果" onclick={() => batchReport = null}><Icon name="close" size={16}/></button>
        {/if}
      </div>
    {/if}
    {#if visible.length}
      <section class="script-table" aria-label="脚本列表">
        {#each visible as task (task.id)}
          <TaskCard {task} {now} expanded={opened === task.id} onexpand={open => opened = open ? task.id : null}/>
        {/each}
      </section>
    {:else}
      <div class="first-run">
        <p>{query ? "没有找到匹配的脚本" : "当前分组没有脚本"}</p>
        <button type="button" class="btn btn-secondary" onclick={() => { query = ""; filter = "all"; }}>显示全部</button>
      </div>
    {/if}
  {/if}
</div>

{#if pendingBatch}
  {@const verb = pendingBatch.kind === "start" ? "启动" : "停止"}
  {@const targets = pendingBatch.targets}
  <ConfirmDialog
    title={verb + " " + targets.length + " 个脚本"}
    message={targets.slice(0, 5).map(t => t.name || t.id).join("、") +
      (targets.length > 5 ? "等 " + targets.length + " 个脚本" : "") +
      (pendingBatch.kind === "stop" ? " 将按各自的停止方式退出。未保存的状态可能丢失。" : " 将依次启动。")}
    confirmLabel={"批量" + verb} tone={pendingBatch.kind === "start" ? "normal" : "danger"}
    busy={batchBusy} onconfirm={() => void runPendingBatch()} oncancel={() => (pendingBatch = null)}
  />
{/if}

{#if reorderOpen}
  <Overlay
    title="调整脚本顺序"
    subtitle="移动后自动保存。"
    onclose={() => (reorderOpen = false)}
  >
    <ul class="reorder-list">
      {#each app.tasks as task, index (task.id)}
        <li class="reorder-row">
          <span class="reorder-name truncate">{task.name || task.id}</span>
          <span class="reorder-id">{task.id}</span>
          <div class="row">
            <button
              type="button"
              class="btn btn-sm btn-ghost"
              aria-label={"上移 " + (task.name || task.id)}
              disabled={reorderBusy || index === 0}
              onclick={() => void move(index, index - 1)}
            >
              ↑
            </button>
            <button
              type="button"
              class="btn btn-sm btn-ghost"
              aria-label={"下移 " + (task.name || task.id)}
              disabled={reorderBusy || index === app.tasks.length - 1}
              onclick={() => void move(index, index + 1)}
            >
              ↓
            </button>
          </div>
        </li>
      {/each}
    </ul>
    {#if reorderError}<p class="field-error">{reorderError}</p>{/if}
  </Overlay>
{/if}

<style>
  .console { container-type: inline-size; }
  .console :global(.page-head) { margin-bottom: 18px; }
  .create { padding-inline: 16px; min-height: 38px; border-radius: 11px; }
  .bar, .filters, .filters button, .search, .report { display: flex; align-items: center; }
  .bar { gap: 12px; flex-wrap: wrap; justify-content: space-between; }
  .filters { gap: clamp(14px, 2vw, 30px); }
  .filters button {
    height: 50px; padding: 0; gap: 7px; border: 0; background: none; color: var(--ink-muted); font-size: 14px;
    position: relative; cursor: pointer; white-space: nowrap; transition: color var(--dur-fast);
  }
  .filters span { font-size: 12px; font-variant-numeric: tabular-nums; color: var(--ink-faint); }
  .filters button::after {
    content: ""; position: absolute; inset: auto 0 -1px; height: 2px; border-radius: 3px;
    background: currentColor; transform: scaleX(0); transition: transform var(--dur-base) var(--ease);
  }
  .filters button:hover { color: var(--ink); }
  .filters button[aria-pressed=true] { font-weight: 600; color: var(--primary); }
  .filters button[aria-pressed=true] span { color: inherit; }
  .filters button[aria-pressed=true]::after { transform: scaleX(1); }
  .search {
    border-radius: 9px; background: var(--surface-2); color: var(--ink-faint);
    padding: 0 9px; gap: 6px; width: clamp(160px, 20vw, 236px); min-width: 0;
  }
  .search input { min-width: 0; min-height: 34px; padding: 0; background: transparent; font-size: 13px; outline: none; }
  .search:focus-within { box-shadow: 0 0 0 2px var(--primary); }
  .search input::placeholder { color: var(--ink-faint); }
  kbd { font: 11px var(--sans); white-space: nowrap; padding: 0 4px 1px; }
  .report { justify-content: space-between; padding: 8px 12px; background: var(--surface-2); border-radius: 8px; font-size: 13px; overflow-wrap: anywhere; }
  .script-table {
    padding-top: 16px;
    --columns: minmax(0, 1.8fr) minmax(98px, .78fr) minmax(125px, 1fr) 183px;
    --column-gap: 12px;
  }
  .first-run { display: grid; justify-items: center; gap: 14px; padding: 12vh 16px; color: var(--ink-muted); font-size: 14px; }
  .welcome { width: min(320px, 100%); height: 118px; display: grid; place-items: center; position: relative; }
  .halo { position: absolute; width: 60%; height: 72%; border: 1px solid color-mix(in srgb, var(--primary) 22%,transparent); border-radius: 50%; rotate: -15deg; }
  .halo::before { content:""; position: absolute; left: 2%; top: 23%; width: 9px; height: 9px; border-radius: 50%; background: var(--action); }
  .halo.outer { width: 82%; height: 86%; opacity: .58; rotate: 12deg; }
  .halo.outer::before { left: auto; right: 1.5%; top: 62%; }
  .welcome img { position: relative; filter: drop-shadow(0 12px 14px #578cff55); animation: rise .48s var(--ease); }
  @keyframes rise { from { opacity: 0; transform: translateY(12px) scale(.87); } }
  @media (max-height: 660px) { .first-run {padding: 4vh 16px;} }
  .first-run h2 { color: var(--ink); font-weight: 600; margin-top: 6px; }
  @media (max-width: 1000px) {
    .script-table { --columns: minmax(0, 1.55fr) 89px minmax(98px, 1fr) 144px; --column-gap: 7px; }
  }
  @container (max-width: 640px) {
    .script-table { --columns: minmax(0, 1fr) 85px 144px; --column-gap: 7px; }
    kbd {display: none;}
    .filters { gap: 10px; }
    .filters button { gap: 4px; }
    .search { width: 135px; }
  }
  @container (max-width: 480px) {
    .script-table { --columns: minmax(0, 1fr) 78px 110px; --column-gap: 5px; }
    .bar { flex-direction: column-reverse; gap: 0; }
    .search { width: 100%; }
    .filters { width: 100%; justify-content: space-between; }
    .night { display: none; }
  }
</style>
