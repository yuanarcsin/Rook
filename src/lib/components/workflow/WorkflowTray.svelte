<script module lang="ts">
  export const WORKFLOW_DRAG_TYPE = "application/x-rook-workflow-task";

  export interface WorkflowTrayDrag {
    id: string;
    clientX: number;
    clientY: number;
  }
</script>

<script lang="ts">
  import type { TaskSnapshot } from "$lib/api";
  import { tick } from "svelte";
  import { engineLabel, matchesTask } from "$lib/utils/console";
  import ScriptIcon from "../ui/ScriptIcon.svelte";
  import Icon from "../ui/Icon.svelte";

  let {
    tasks,
    placed,
    selectedId,
    onlocate,
    onadd,
    ondrag,
    ondrop,
  }: {
    tasks: TaskSnapshot[];
    placed: ReadonlySet<string>;
    selectedId: string | null;
    onlocate: (id: string) => void;
    onadd: (id: string) => void;
    ondrag?: (drag: WorkflowTrayDrag | null) => void;
    ondrop?: (drag: WorkflowTrayDrag) => void;
  } = $props();

  let gesture: (WorkflowTrayDrag & { pointerId: number; dragging: boolean }) | null = null;
  let suppressClickFor: string | null = null;
  let query = $state("");
  let searching = $state(false);
  let searchInput = $state<HTMLInputElement>();
  let filtered = $derived(tasks.filter(task => matchesTask(task, query)));

  async function toggleSearch() {
    searching = !searching;
    query = "";
    await tick();
    if (searching) searchInput?.focus();
  }

  function pointerStart(event: PointerEvent, id: string) {
    if (!event.isPrimary || event.button !== 0) return;
    suppressClickFor = null;
    if (!ondrop || placed.has(id)) return;

    gesture = {
      id,
      pointerId: event.pointerId,
      clientX: event.clientX,
      clientY: event.clientY,
      dragging: false,
    };
    if (event.isTrusted) {
      (event.currentTarget as HTMLButtonElement).setPointerCapture(event.pointerId);
    }
  }

  function pointerMove(event: PointerEvent) {
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    const distance = Math.hypot(event.clientX - gesture.clientX, event.clientY - gesture.clientY);
    if (!gesture.dragging && distance < 6) return;
    gesture.dragging = true;
    ondrag?.({ id: gesture.id, clientX: event.clientX, clientY: event.clientY });
  }

  function pointerEnd(event: PointerEvent, drop: boolean) {
    if (!gesture || gesture.pointerId !== event.pointerId) return;
    const { id, dragging } = gesture;
    gesture = null;
    if (!dragging) return;

    suppressClickFor = id;
    ondrag?.(null);
    if (drop && !placed.has(id)) {
      ondrop?.({ id, clientX: event.clientX, clientY: event.clientY });
    }
  }

  function clickTask(event: MouseEvent, id: string) {
    if (event.detail > 0 && suppressClickFor === id) {
      suppressClickFor = null;
      return;
    }
    if (placed.has(id)) onlocate(id);
    else onadd(id);
  }

  function dragTask(event: DragEvent, id: string) {
    if (placed.has(id) || !event.dataTransfer) {
      event.preventDefault();
      return;
    }
    event.dataTransfer.effectAllowed = "copy";
    event.dataTransfer.setData(WORKFLOW_DRAG_TYPE, id);
  }
</script>

<section class="tray" aria-label="脚本库">
  <div class="tray-heading">
    {#if searching}
      <input type="search" bind:this={searchInput} bind:value={query} placeholder="搜索脚本" aria-label="搜索脚本"
        onkeydown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            event.preventDefault();
            void toggleSearch();
          }
        }} />
    {:else}
      <h2>脚本库</h2>
    {/if}
    {#if tasks.length}
      <button type="button" class="icon-btn tiny" aria-label={searching ? "关闭搜索" : "搜索脚本"}
        title={searching ? "关闭搜索" : "搜索脚本"} onclick={toggleSearch}>
        <Icon name={searching ? "close" : "search"} size={16}/>
      </button>
    {/if}
  </div>

  {#if tasks.length}
    {#if filtered.length}
      <ul class="tray-list">
        {#each filtered as task (task.id)}
          {@const name = task.name || task.id}
          {@const service = task.kind === "service"}
          {@const kind = !service ? "分阶段任务" : task.restartMode === "never" ? "运行一次" : "常驻运行"}
          {@const included = placed.has(task.id)}
          <li>
            <button
              type="button"
              class="tray-task"
              class:included
              class:current={selectedId === task.id}
              draggable={!included && !ondrop}
              aria-label={included ? "定位 " + name + "，" + kind : "添加 " + name + "，" + kind}
              title={(included ? "在画布中定位 " : "点击或拖入画布 · ") + name + " · " + kind}
              onclick={(event) => clickTask(event, task.id)}
              onpointerdown={(event) => pointerStart(event, task.id)}
              onpointermove={pointerMove}
              onpointerup={(event) => pointerEnd(event, true)}
              onpointercancel={(event) => pointerEnd(event, false)}
              onlostpointercapture={(event) => pointerEnd(event, false)}
              ondragstart={(event) => dragTask(event, task.id)}
            >
              <ScriptIcon engine={engineLabel(task)} compact />
              <span class="truncate">{name}</span>
              <span class="add-glyph"><Icon name={included ? "check" : "plus"} size={15} /></span>
            </button>
          </li>
        {/each}
      </ul>
    {:else}
      <p class="tray-empty" role="status">没有匹配的脚本</p>
    {/if}
  {:else}
    <p class="tray-empty">暂无脚本</p>
  {/if}
</section>

<style>
  .tray {
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .tray-heading, .tray-task { display: flex; align-items: center; gap: 6px; }
  .tray-heading { justify-content: space-between; padding: 0 6px 0 10px; min-height: 30px; }
  h2 { font-size: 13px; color: var(--ink-muted); font-weight: 500; }
  .tray-heading input {
    min-width: 0; padding: 0 8px; min-height: 28px;
    border-radius: 8px; background: var(--pane); font-size: 13px;
  }
  .tray-empty { padding: 12px; color: var(--ink-faint); font-size: 13px; }
  .tray-list {
    min-height: 0; padding: 2px; margin: 0;
    list-style: none; overflow-y: auto; overscroll-behavior: contain; scrollbar-width: thin;
  }
  .tray-task {
    width: 100%; min-height: 46px; padding: 6px 7px;
    font-size: 13px; border: 0; border-radius: 10px; color: var(--ink);
    text-align: left; background: transparent; cursor: grab;
    touch-action: pan-y; user-select: none;
    transition: background var(--dur-fast),color var(--dur-fast);
  }
  .tray-task:active { cursor: grabbing; }
  .tray-task.included { cursor: pointer; color: var(--ink-muted); }
  .tray-task.current, .tray-task:hover { background: var(--pane); color: var(--primary); }
  .add-glyph { margin-left: auto; display: grid; flex: none; color: var(--primary); }
  .included .add-glyph { color: var(--ink-faint); opacity: .72; }
  .tray-task:focus-visible { outline-offset: -2px; }
</style>
