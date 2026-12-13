<script lang="ts">
  import { app } from "$lib/state/app.svelte";
  import { loadEventLog } from "$lib/services/logs";
  import { filterEventLines, parseEventLine } from "$lib/utils/event-filter";
  import { formatBytes, copyText, errorMessage, highlightText } from "$lib/utils/task-utils";
  import Icon from "../ui/Icon.svelte";
  import LogSearch from "./LogSearch.svelte";

  let view = $state.raw<Awaited<ReturnType<typeof loadEventLog>> | null>(null);
  let loading = $state(false);
  let error = $state("");
  let search = $state("");
  let selectedTask = $state<string | null>(null);
  let transitionsOnly = $state(false);
  let expanded = $state.raw<{ index: number; raw: string } | null>(null);
  let copyNotice = $state("");
  let request = 0;

  const tasks = $derived(new Map(app.tasks.map((task) => [task.id, task.name || task.id])));
  const lines = $derived(view?.lines ?? []);
  const filtered = $derived(filterEventLines(lines, {
    taskId: selectedTask,
    taskNames: search.trim() ? tasks : undefined,
    runId: app.logRunId,
    transitionsOnly,
    search,
  }));
  const rows = $derived(filtered.slice().reverse().map((raw) => ({ raw, record: parseEventLine(raw) })));

  $effect(() => {
    if (selectedTask !== null && !tasks.has(selectedTask)) selectedTask = null;
  });

  $effect(() => {
    void load(app.logRunId);
  });

  $effect(() => {
    // 筛选后同一位置会指向另一条事件，不能沿用旧事件的展开和复制状态。
    if (expanded && rows[expanded.index]?.raw !== expanded.raw) {
      expanded = null;
      copyNotice = "";
    }
  });

  async function copyLine(index: number, raw: string) {
    const ok = await copyText(raw);
    if (expanded?.index === index && expanded.raw === raw) {
      copyNotice = ok ? "已复制" : "复制失败，请手动选择原文";
    }
  }

  async function load(run: string | null) {
    const current = ++request;
    loading = true;
    error = "";
    try {
      const next = await loadEventLog(run ? 2000 : 200);
      if (current === request) view = next;
    } catch (failure) {
      if (current === request) error = errorMessage(failure);
    } finally {
      if (current === request) loading = false;
    }
  }

  function clearFilters() {
    app.logRunId = null;
    search = "";
    selectedTask = null;
    transitionsOnly = false;
  }
</script>

{#snippet highlight(text: string)}
  {#each highlightText(text, search) as segment}{#if segment.hit}<mark>{segment.text}</mark>{:else}{segment.text}{/if}{/each}
{/snippet}

<div class="log-pane">
  <div class="tools">
    <select aria-label="筛选脚本" bind:value={selectedTask}>
      <option value={null}>全部脚本</option>
      {#each app.tasks as task (task.id)}
        <option value={task.id}>{task.name || task.id}</option>
      {/each}
    </select>
    <LogSearch bind:value={search} placeholder="搜索事件" />
    <button type="button" class="btn btn-sm" aria-pressed={transitionsOnly}
      onclick={() => (transitionsOnly = !transitionsOnly)}>只看状态变化</button>
    <button type="button" class="icon-btn" aria-label="刷新事件" title="刷新事件"
      onclick={() => void load(app.logRunId)} disabled={loading}>
      <Icon name="refresh" />
    </button>
  </div>

  {#if app.logRunId}
    <div class="log-meta">
      <span>运行 <code>{app.logRunId}</code></span>
      <button type="button" class="btn-link" onclick={() => (app.logRunId = null)}>清除运行筛选</button>
    </div>
  {/if}
  {#if error}
    <p class="log-error" role="alert">{view ? "刷新失败，已保留上次读取的内容。" : ""}{error}</p>
  {/if}
  {#if !view}
    {#if !error}<p class="log-empty">正在读取…</p>{/if}
  {:else if !rows.length}
    <div class="log-empty">
      {#if search.trim() || selectedTask || app.logRunId || transitionsOnly}
        最近 {lines.length} 条事件中没有匹配项
        <button class="btn-link" type="button" onclick={clearFilters}>清除筛选</button>
      {:else}
        暂无应用事件
      {/if}
    </div>
  {:else}
    <div class="event-list" aria-label="应用事件，最新在前">
      {#each rows as row, index (index)}
        {@const record = row.record}
        {@const open = expanded?.index === index && expanded.raw === row.raw}
        <button type="button" class="event-row" aria-expanded={open}
          title={open ? "收起原文" : "查看原文"}
          onclick={() => {
            copyNotice = "";
            expanded = open ? null : { index, raw: row.raw };
          }}>
          {#if record}
            <span class="event-time">{record.time}</span>
            <span class="event-name" class:warn={record.level === "warn"} class:danger={record.level === "error"}
              title={record.event}>{@render highlight(record.event)}</span>
            <span class="event-msg">{@render highlight(record.message)}</span>
            {#if record.task}
              <span class="source truncate" title={record.extra}>{@render highlight(tasks.get(record.task) || record.task)}</span>
            {/if}
          {:else}
            <span class="event-msg raw">{@render highlight(row.raw)}</span>
          {/if}
          <span class="chevron"><Icon name="chevron" size={16} /></span>
        </button>
        {#if open}
          <div class="event-raw">
            <pre>{@render highlight(row.raw)}</pre>
            <div class="row">
              <button type="button" class="btn btn-sm btn-ghost" onclick={() => void copyLine(index, row.raw)}>
                <Icon name="copy" size={16} />复制原始行
              </button>
              <span class="detail-note" role="status">{copyNotice}</span>
            </div>
          </div>
        {/if}
      {/each}
    </div>
  {/if}
  {#if view}
    <div class="log-meta">
      <span class="truncate" title={view.path}>{view.path}</span>
      <span>显示 {rows.length} / {view.truncated ? "最近 " : ""}{lines.length} 条 · {formatBytes(view.totalBytes)}</span>
    </div>
  {/if}
</div>

<style>
  .tools {
    display: flex;
    gap: var(--s-2);
    align-items: center;
  }
  .tools select {
    width: clamp(124px, 22cqw, 235px);
    min-height: 35px;
    font-size: var(--fs-4);
    text-overflow: ellipsis;
  }
  .tools button[aria-pressed="true"] {
    background: var(--primary-soft);
    color: var(--primary);
  }
  .log-meta { justify-content: space-between; font-size: 12px; flex-wrap: nowrap; }
  .log-meta :last-child { flex: none; }
  .log-empty, .log-error { overflow-wrap: anywhere; }
  .event-list { box-shadow: none; border: 1px solid var(--hairline); min-height: 130px; }
  .event-row {
    grid-template-columns: 65px minmax(100px, 20%) 1fr minmax(80px, 19%) 16px;
    align-items: center;
    min-height: 39px;
    gap: var(--s-2);
  }
  .event-row[aria-expanded="true"] { background-color: var(--surface-2); }
  .warn { color: var(--warn); }
  .danger { color: var(--danger); }
  .source { color: var(--ink-muted); font-size: 12px; }
  .raw { grid-column: 1 / -2; }
  .event-raw {
    margin-inline: 0;
    padding: var(--s-3);
  }
  .event-raw pre {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    line-height: 1.7;
    margin-bottom: var(--s-2);
    user-select: text;
  }
  .chevron {
    display: flex;
    grid-column: -2;
    color: var(--ink-faint);
    transition: transform var(--dur-fast) var(--ease);
  }
  [aria-expanded="true"] .chevron { transform: rotate(180deg); }
  mark {
    background: color-mix(in srgb, var(--warn) 24%, transparent);
    color: inherit;
    border-radius: 3px;
  }
  @container (max-width: 660px) {
    .event-row { grid-template-columns: 64px 1fr 28% 16px; gap: 2px 6px; }
    .event-msg:not(.raw) { grid-row: 2; grid-column: 2 / -2; }
    .event-name { grid-column: 2; }
  }
</style>
