<script lang="ts">
  import { tick } from "svelte";
  import { readTaskLog, type TaskSnapshot } from "$lib/api";
  import { app } from "$lib/state/app.svelte";
  import { errorMessage } from "$lib/utils/task-utils";
  import Icon from "../ui/Icon.svelte";

  let { task, onclose }: { task: TaskSnapshot; onclose?: () => void } = $props();
  let pane = $state<HTMLDivElement>();
  let frozen = $state(false);
  let lines = $state.raw<string[]>([]);
  let message = $state("");
  let active = $derived(task.runtime?.status === "running" || task.runtime?.status === "starting" ||
    task.runtime?.status === "stopping" || (task.run != null && task.run.close === null));
  let session = $derived(task.run ? task.run.runId + '/' + task.run.attempt : task.runtime?.instanceId);

  $effect(() => {
    // 冻结当前输出不应把旧实例的日志带到下一次运行。
    if (session != null) {
      frozen = false;
      lines = [];
      message = "";
    }
  });

  // 每次只为选中的脚本读一个小尾部。切换实例或隐藏窗口后不再使用旧响应。
  $effect(() => {
    const id = task.id;
    const follow = active;
    const instance = session;
    if (frozen) return;
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    let reading = false;
    async function refresh() {
      if (disposed || document.hidden || reading) return;
      reading = true;
      clearTimeout(timer);
      try {
        const log = await readTaskLog(id, { tailLines: 36, maxBytes: 16384 });
        if (disposed || instance !== session) return;
        lines = log.lines;
        message = log.warning ?? "";
        await tick();
        if (pane && !disposed) pane.scrollTop = pane.scrollHeight;
      } catch (err) {
        if (disposed) return;
        lines = [];
        message = (err as {stage?: string})?.stage === "log_missing" ? "" : errorMessage(err);
      } finally {
        reading = false;
        if (!disposed && follow && !document.hidden) timer = setTimeout(refresh, 1200);
      }
    }
    void refresh();
    document.addEventListener("visibilitychange", refresh);
    return () => {
      disposed = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  });

  function checkScroll() {
    if (pane && pane.scrollHeight - pane.scrollTop - pane.clientHeight > 8) frozen = true;
  }
</script>

<section class="output" aria-label={task.name + " 最近输出"}>
  <header>
    <Icon name="terminal" size={17} />
    <strong>输出</strong>
    {#if onclose && task.runtime?.pid}<span class="pid">PID {task.runtime.pid}</span>{/if}
    <div class="grow"></div>
    {#if active || frozen}
      <button type="button" aria-pressed={!frozen} title={frozen ? "恢复滚动和刷新" : "暂停滚动和刷新"} onclick={() => frozen = !frozen}>
        <Icon name={frozen ? "play" : "pause"} size={14} />{frozen ? "继续跟随" : "跟随中"}
      </button>
    {/if}
    <button type="button" onclick={() => app.openLogsFor(task.id)}>完整日志 <Icon name="chevron-right" size={14} /></button>
    {#if onclose}
      <button type="button" aria-label="关闭输出" onclick={onclose}><Icon name="close" size={16} /></button>
    {/if}
  </header>
  <div class="stream" bind:this={pane} onscroll={checkScroll}>
    {#each lines as line}
      {@const stamp = line.match(/^(?:\d{4}-\d{2}-\d{2}[ T])?\d\d:\d\d:\d\d(?:\.\d+)?/)}
      <div class:warn={/\bwarn(ing)?\b/i.test(line)} class:err={/\b(error|fatal|exception|failed)\b/i.test(line)}>{#if stamp}<span class="quiet">{stamp[0]}</span>{line.slice(stamp[0].length)}{:else}{line || " "}{/if}</div>
    {:else}
      {#if !message}<span class="quiet">{active ? "等待脚本输出…" : "暂无输出"}</span>{/if}
    {/each}
    {#if message}<span class="warn">{message}</span>{/if}
  </div>
</section>

<style>
  .output {
    background: linear-gradient(110deg,var(--surface-2),var(--card-inset)); color: var(--ink-muted); border-radius: var(--r-md); overflow: hidden;
    margin: 0 0 20px; animation: reveal var(--dur-base) var(--ease);
  }
  header, button { display: flex; align-items: center; gap: 6px; }
  header { font-size: 12px; height: 41px; padding: 0 12px 0 17px; }
  header > :global(svg), strong { color: var(--primary); }
  strong { margin-right: 6px; flex: none; font-size: 13px; }
  button { padding: 5px 7px; gap: 3px; border: 0; border-radius: 6px; color: var(--ink-muted); background: transparent; font-size: 12px; cursor: pointer; white-space: nowrap; }
  button:hover { color: var(--primary); background: var(--surface); }
  .pid { color: var(--ink-faint); margin-left: 8px; font: 12px var(--mono); white-space: nowrap; }
  .stream {
    height: 110px; height: clamp(88px, round(down, 15vh, 22px), 198px); overflow: auto; line-height: 22px; color: var(--ink);
    padding: 0 18px; margin-block: 3px 14px; font: 13px/22px var(--mono); white-space: normal; overflow-wrap: anywhere;
    overscroll-behavior: contain; overflow-anchor: none;
  }
  .stream > div { white-space: pre-wrap; }
  .quiet { color: var(--ink-faint); }
  .warn { color: var(--warn); }
  .err { color: var(--danger); }
  @media (max-width: 810px) { .pid {display:none;} }
  @keyframes reveal { from { opacity: .3; transform: translateY(-5px); } }
</style>
