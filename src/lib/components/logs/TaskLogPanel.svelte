<script lang="ts">
  import { onMount } from "svelte";
  import { app } from "$lib/state/app.svelte";
  import type { LogViewState } from "$lib/state/log-view.svelte";
  import {
    LOG_POLL_MS, TAIL_OPTIONS, filterLogLines, nextMatch, shouldAutoScroll, splitLogPrefix,
  } from "$lib/utils/log-poll";
  import { formatTimestamp } from "$lib/utils/format";
  import { copyText, formatBytes, highlightText } from "$lib/utils/task-utils";
  import Icon from "../ui/Icon.svelte";
  import LogSearch from "./LogSearch.svelte";

  let { log }: { log: LogViewState } = $props();
  let body = $state<HTMLElement | null>(null);
  let visible = $state(true);
  let context = $state(false);
  let detached = $state(false);
  let copyNotice = $state("");
  let copyTimer: ReturnType<typeof setTimeout>;
  const query = $derived(log.search.trim());
  const lines = $derived(log.view?.lines ?? []);
  const matches = $derived(filterLogLines(lines, query));
  const shown = $derived(context ? lines : matches);
  const rows = $derived.by(() => {
    const hits = query ? new Set(matches) : null;
    let index = 0;
    return shown.map((text) => ({ text, match: hits?.has(text) ? index++ : -1 }));
  });
  let active = $state(-1);
  $effect(() => {
    void matches;
    active = -1;
    if (!query) context = false;
  });

  // 计时器和读取都属于本面板。切到「应用事件」时，旧响应也不能再写回。
  onMount(() => {
    visible = !document.hidden;
    return () => {
      clearTimeout(copyTimer);
      log.cancelPending();
    };
  });

  $effect(() => {
    if (log.taskId) void log.loadFiles();
  });

  $effect(() => {
    // 读取函数在第一个 await 前追踪任务、文件和行数。
    detached = false;
    copyNotice = "";
    void log.load(false);
  });

  $effect(() => {
    if (!visible || !log.live) return;
    const timer = setInterval(() => void log.load(true), LOG_POLL_MS);
    return () => clearInterval(timer);
  });

  function visibilityChanged() {
    visible = !document.hidden;
    if (visible && log.live) void log.load(true);
  }

  function toggleFollow() {
    detached = false;
    log.follow = !log.follow;
    if (log.follow) {
      active = -1;
      void log.load(true);
    }
  }

  // 向上查看时，冻结整段尾部，避免轮转或新增行把正在读的内容挤出窗口。
  function scrolled() {
    if (!body || log.isArchive) return;
    const atBottom = body.scrollHeight - body.clientHeight - body.scrollTop <= 6;
    if (!atBottom && log.follow) {
      detached = true;
      log.follow = false;
    } else if (atBottom && detached) {
      toggleFollow();
    }
  }

  function step(direction: 1 | -1) {
    if (!matches.length) return;
    detached = false;
    log.follow = false;
    active = nextMatch(active, matches.length, direction);
  }

  $effect(() => {
    if (!body || !rows.length) return;
    if (active >= 0) {
      const target = body.querySelector<HTMLElement>(".current");
      if (target) {
        const delta = target.getBoundingClientRect().top - body.getBoundingClientRect().top;
        body.scrollTop += delta - (body.clientHeight - target.offsetHeight) / 2;
      }
    } else if (shouldAutoScroll(log.follow, !!log.view)) {
      body.scrollTop = body.scrollHeight;
    }
  });

  async function copy(text: string, success: string) {
    const id = log.taskId;
    const file = log.fileId;
    const ok = await copyText(text);
    if (log.taskId !== id || log.fileId !== file) return;
    copyNotice = ok ? success : "复制失败，请手动选择文本";
    clearTimeout(copyTimer);
    copyTimer = setTimeout(() => (copyNotice = ""), 2200);
  }
</script>

<svelte:document onvisibilitychange={visibilityChanged} />

<div class="log-pane">
  <div class="tools">
    <select
      class="task"
      aria-label="脚本"
      value={log.taskId ?? ""}
      onchange={(event) => (app.logTaskId = event.currentTarget.value)}
    >
      {#each app.tasks as task (task.id)}
        <option value={task.id}>{task.name || task.id}</option>
      {/each}
    </select>
    <LogSearch bind:value={log.search} placeholder="搜索日志" onstep={step}>
      <span class="count" role="status">
        {active >= 0 ? (active + 1) + " / " : ""}{matches.length} 行
      </span>
      {#each [-1, 1] as direction}
        {@const label = direction === -1 ? "上一条匹配" : "下一条匹配"}
        <button
          type="button"
          class="icon-btn tiny"
          class:up={direction === -1}
          aria-label={label}
          title={label + (direction === -1 ? "（Shift + Enter）" : "（Enter）")}
          disabled={!matches.length}
          onclick={() => step(direction === -1 ? -1 : 1)}
        >
          <Icon name="chevron" size={16} />
        </button>
      {/each}
    </LogSearch>
    <div class="controls">
      {#if query}
        <button
          type="button"
          class="btn btn-sm"
          aria-pressed={context}
          title={context ? "只显示匹配行" : "显示匹配行前后的输出"}
          onclick={() => (context = !context)}
        >上下文</button>
      {/if}
      {#if !log.isArchive}
        <button
          type="button"
          class="btn btn-sm live"
          aria-label="实时跟随"
          aria-pressed={log.live}
          title={log.live ? "暂停刷新，保留当前内容" : "恢复刷新并跳到最新输出"}
          onclick={toggleFollow}
        >
          <span class="dot"></span>{log.live ? "跟随中" : "继续跟随"}
        </button>
      {/if}
      <button type="button" class="icon-btn" aria-label="刷新日志" title="刷新日志和文件列表"
        disabled={log.loading} onclick={() => void log.refresh()}>
        <Icon name="refresh" />
      </button>
      <button type="button" class="icon-btn" aria-label="复制显示的日志" title={"复制显示的 " + shown.length + " 行"}
        disabled={!shown.length} onclick={() => void copy(shown.join("\n"), "已复制 " + shown.length + " 行")}>
        <Icon name="copy" />
      </button>
    </div>
  </div>

  {#if log.filesError}<p class="log-note">{log.filesError}</p>{/if}
  {#if log.view?.warning}<p class="log-note">{log.view.warning}</p>{/if}
  {#if log.error}
    <p class="log-error" role="alert">
      {log.view ? "刷新失败，已保留上次读取的内容。" : ""}{log.error}
    </p>
  {/if}

  <div class="output">
    {#if !log.view || !rows.length}
      <div class="blank">
        <Icon name="terminal" size={25} />
        {#if log.error}
          <button class="btn btn-sm btn-ghost" type="button" onclick={() => void log.refresh()}>重新读取</button>
        {:else if log.missing}
          还没有日志文件
        {:else if !log.view}
          正在读取…
        {:else if query}
          最近 {lines.length} 行中没有匹配项
          <button class="btn-link" type="button" onclick={() => (log.search = "")}>清除搜索</button>
        {:else}
          暂无输出
        {/if}
      </div>
    {:else}
      <!-- svelte-ignore a11y_no_noninteractive_tabindex -- 日志区可用方向键与 PageUp / PageDown 滚动 -->
      <div class="log-view" bind:this={body} tabindex="0" aria-label="脚本日志（只读）" onscroll={scrolled}>
        {#each rows as row, index (index)}
          {@const prefix = splitLogPrefix(row.text)}
          <div
            class="line"
            class:current={row.match >= 0 && row.match === active}
            class:warn={prefix.tone === "warn"}
            class:danger={prefix.tone === "danger"}
          >
            {#if row.match >= 0}
              {#each highlightText(row.text, query) as part}{#if part.hit}<mark>{part.text}</mark>{:else}{part.text}{/if}{/each}
            {:else}
              {#if prefix.time}<span class="time">{prefix.time}</span>{/if}{prefix.message}
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    <div class="footer">
      <select class="file" aria-label="日志文件" value={log.selectedFile} title={log.selectedFile}
        onchange={(event) => log.selectFile(event.currentTarget.value)}>
        <option value="current.log">当前日志</option>
        {#each log.files as file (file.id)}
          {#if !file.current}
            <option value={file.id}>{file.name}（{formatBytes(file.size)}）</option>
          {/if}
        {/each}
      </select>
      <select aria-label="读取行数" bind:value={log.tailLines}>
        {#each TAIL_OPTIONS as option (option)}
          <option value={option}>最近 {option} 行</option>
        {/each}
      </select>
      {#if log.view}
        {@const view = log.view}
        <button class="path truncate" type="button" aria-label="复制日志路径" title={"复制路径 · " + view.path}
          onclick={() => void copy(view.path, "已复制路径")}>复制路径</button>
        <span class="meta" title={"修改于 " + formatTimestamp(view.modifiedAt) + " · 最多读取 256 KB"}>
          {view.truncated ? "末尾 " : ""}{lines.length} 行 · {formatBytes(view.totalBytes)}
        </span>
      {/if}
    </div>
    {#if copyNotice}<span class="copy" role="status">{copyNotice}</span>{/if}
  </div>
</div>

<style>
  .tools, .controls, .footer, .blank {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .tools { flex-wrap: wrap; }
  .controls { gap: 2px; }
  select {
    width: auto;
    min-height: 35px;
    font-size: var(--fs-4);
    text-overflow: ellipsis;
  }
  .task { width: clamp(124px, 22cqw, 235px); }
  .count, .meta {
    flex: none;
    white-space: nowrap;
    font-size: 12px;
    color: var(--ink-muted);
    font-variant-numeric: tabular-nums;
  }
  .up { transform: rotate(180deg); }
  .btn[aria-pressed="true"] { color: var(--primary); background-color: var(--primary-soft); }
  .live { width: 96px; font-size: var(--fs-4); }
  .live[aria-pressed="true"] { color: var(--success); background: var(--success-soft); }
  .dot { width: 7px; height: 7px; border-radius: 50%; background: currentColor; }
  .live[aria-pressed="false"] .dot { background: var(--warn); }
  .output {
    flex: 1;
    min-height: 140px;
    display: flex;
    flex-direction: column;
    position: relative;
    background: var(--card-inset);
    border-radius: var(--r-md);
    overflow: hidden;
  }
  .log-view {
    margin-block: var(--s-3) var(--s-1);
    padding: 0;
    background: transparent;
    color: var(--ink);
    box-shadow: none;
    border-radius: 0;
    outline-offset: -3px;
    white-space: normal;
    font-size: 13px;
    line-height: 1.75;
    user-select: text;
    overflow-anchor: none;
    overscroll-behavior: contain;
  }
  .blank {
    flex: 1;
    flex-direction: column;
    justify-content: center;
    font-size: var(--fs-4);
    color: var(--ink-muted);
  }
  .line {
    white-space: pre-wrap;
    min-height: 1lh;
    padding-inline: var(--s-4);
  }
  .time { color: var(--ink-faint); }
  .warn { color: var(--warn); }
  .danger { color: var(--danger); }
  .line.current {
    background: var(--primary-soft);
    box-shadow: inset 3px 0 var(--primary);
  }
  .line mark { background: color-mix(in srgb, var(--warn) 24%, transparent); }
  .footer {
    padding: 5px var(--s-3) 5px 6px;
  }
  .footer select {
    background-color: transparent;
    font-size: 12px;
    padding-left: 8px;
    min-height: 28px;
    flex: none;
  }
  .file { max-width: min(23cqw, 200px); }
  .footer select:hover { background-color: var(--surface-2); }
  .path {
    flex: 1;
    min-width: 0;
    padding: 0;
    border: none;
    background: none;
    font-size: 12px;
    text-align: left;
    color: var(--ink-faint);
    cursor: pointer;
  }
  .path:hover { color: var(--primary); }
  .copy {
    position: absolute;
    right: 12px;
    bottom: 50px;
    padding: 6px var(--s-3);
    color: var(--surface);
    background: var(--ink);
    border-radius: var(--r-sm);
    font-size: var(--fs-4);
  }
  .log-note, .log-error {
    overflow-wrap: anywhere;
    max-height: 72px;
    overflow: auto;
    flex: none;
  }
  .log-error { padding: 8px var(--s-3); }
  @container (max-width: 670px) {
    .tools:has(.count) .controls { width: 100%; justify-content: flex-end; }
    .task { width: 125px; }
  }
  @container (max-width: 470px) {
    .controls { width: 100%; justify-content: flex-end; }
    .meta { display: none; }
    .file { max-width: 32cqw; }
  }
</style>
