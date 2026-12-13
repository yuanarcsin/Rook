<script lang="ts">
  import { tick, untrack } from "svelte";
  import type { TaskSnapshot } from "$lib/api";
  import { displayStatus, displayStatusLabel, statusTone } from "$lib/utils/task-utils";
  import {
    NODE_HEIGHT, NODE_WIDTH, linkLabel, routeConnection, wirePath,
    type BoardNodes, type WorkflowLink, type WorkflowPoint,
  } from "$lib/utils/workflow";
  import { engineLabel } from "$lib/utils/console";
  import ScriptIcon from "../ui/ScriptIcon.svelte";
  import Icon from "../ui/Icon.svelte";
  import { WORKFLOW_DRAG_TYPE, type WorkflowTrayDrag } from "./WorkflowTray.svelte";

  let {
    tasks, nodes, links, selectedId, selectedLinkId, linkingFrom, candidates, trayDrag, locked,
    onclear, onselect, onconnect, onselectlink, onmove, onadd,
  }: {
    tasks: TaskSnapshot[];
    nodes: BoardNodes;
    links: WorkflowLink[];
    selectedId: string | null;
    selectedLinkId: string | null;
    linkingFrom: string | null;
    candidates: ReadonlySet<string>;
    trayDrag: WorkflowTrayDrag | null;
    locked: boolean;
    onclear: () => void;
    onselect: (id: string) => void;
    onconnect: (id: string, keyboard: boolean) => void;
    onselectlink: (link: WorkflowLink) => void;
    onmove: (id: string, point: WorkflowPoint) => void;
    onadd: (id: string, point: WorkflowPoint) => void;
  } = $props();

  let viewport = $state<HTMLDivElement>();
  let diagram = $state<HTMLDivElement>();
  let viewWidth = $state(0);
  let viewHeight = $state(0);
  let zoom = $state(1);
  let pointer = $state<WorkflowPoint | null>(null);
  let hoveredTarget = $state<string | null>(null);
  let htmlDrag = $state(false);
  let moving = $state<{ id: string; pointerId: number; start: WorkflowPoint; offset: WorkflowPoint; point: WorkflowPoint | null } | null>(null);
  let movedByPointer = false;

  let taskById = $derived(new Map(tasks.map((task) => [task.id, task])));
  let offset = $state({ x: 0, y: 0 });
  let pan = $state<{ x: number; y: number; id: number } | null>(null);
  let automatic = $state(true);
  let count = $derived(Object.keys(nodes).length);
  let preview = $derived(trayDrag ? dropPoint(trayDrag.clientX, trayDrag.clientY) : null);
  let linkPoint = $derived(linkingFrom && Object.hasOwn(nodes, linkingFrom) ? pointOf(linkingFrom) : null);
  let cursorEnd = $derived(
    hoveredTarget && candidates.has(hoveredTarget) && Object.hasOwn(nodes, hoveredTarget)
      ? inlet(pointOf(hoveredTarget))
      : pointer ?? (linkPoint && { x: linkPoint.x + NODE_WIDTH + 72, y: linkPoint.y + NODE_HEIGHT / 2 }),
  );

  const shortLinkLabel = { ready: "就绪", after_success: "成功", after_service_success: "回执" };

  let routes = $derived.by(() => {
    const targets = new Map(links.filter(l => l.kind !== "ready").map(l => [l.target, l.source]));
    return links.map(link => {
      const shift = link.kind === "ready" && targets.get(link.target) === link.source ? 24 : 0;
      const route = routeConnection(outlet(pointOf(link.source), shift), inlet(pointOf(link.target), shift));
      return { ...route, link };
    });
  });

  function pointOf(id: string): WorkflowPoint {
    return moving?.id === id && moving.point ? moving.point : nodes[id];
  }

  function outlet(point: WorkflowPoint, offset = 0): WorkflowPoint {
    return { x: point.x + NODE_WIDTH + 2, y: point.y + NODE_HEIGHT / 2 + offset };
  }

  function inlet(point: WorkflowPoint, offset = 0): WorkflowPoint {
    return { x: point.x - 5, y: point.y + NODE_HEIGHT / 2 + offset };
  }

  function atPoint(clientX: number, clientY: number): WorkflowPoint | null {
    const rect = diagram?.getBoundingClientRect();
    return rect ? { x: (clientX - rect.left) / zoom, y: (clientY - rect.top) / zoom } : null;
  }

  export function dropPoint(clientX: number, clientY: number, commit = false): WorkflowPoint | null {
    const area = viewport?.getBoundingClientRect();
    if (!area || clientX < area.left || clientX >= area.right || clientY < area.top || clientY >= area.bottom) return null;
    if (commit) automatic = false;
    const point = atPoint(clientX, clientY);
    return point && roundPoint({ x: point.x - NODE_WIDTH / 2, y: point.y - NODE_HEIGHT / 2 });
  }

  export function availableWidth(): number {
    return viewWidth / zoom;
  }

  function roundPoint({ x, y }: WorkflowPoint): WorkflowPoint {
    return { x: Math.round(x), y: Math.round(y) };
  }

  // 视图变换与草稿坐标分离。拖动空白处和改变缩放都不会触发保存。
  $effect(() => {
    if (!count) {
      automatic = true;
      offset = { x: 0, y: 0 };
      zoom = 1;
    } else if (automatic && viewWidth && viewHeight) untrack(fit);
  });

  export function fit() {
    if (!viewWidth || !viewHeight || !count) return;
    const points = Object.values(nodes);
    const left = Math.min(...points.map(p => p.x));
    const top = Math.min(...points.map(p => p.y));
    const right = Math.max(...points.map(p => p.x)) + NODE_WIDTH;
    const bottom = Math.max(...points.map(p => p.y)) + NODE_HEIGHT;
    zoom = Math.max(.4, Math.min(1, (viewWidth - 56) / (right - left), (viewHeight - 92) / (bottom - top)));
    offset = roundPoint({ x: (viewWidth - (right + left) * zoom) / 2, y: (viewHeight - (bottom + top) * zoom) / 2 - 10 });
    automatic = true;
  }

  function zoomTo(value: number, cx = viewWidth / 2, cy = viewHeight / 2) {
    const next = Math.max(.4, Math.min(1.6, value));
    automatic = false;
    offset = { x: cx - (cx - offset.x) * next / zoom, y: cy - (cy - offset.y) * next / zoom };
    zoom = next;
  }

  function wheel(event: WheelEvent) {
    if (!count || moving || pan || !viewport) return;
    event.preventDefault();
    const rect = viewport.getBoundingClientRect();
    if (event.ctrlKey || event.metaKey) {
      zoomTo(zoom * Math.exp(-event.deltaY * .005), event.clientX - rect.left, event.clientY - rect.top);
    } else {
      automatic = false;
      offset = { x: offset.x - event.deltaX, y: offset.y - event.deltaY };
    }
  }

  function panStart(event: PointerEvent) {
    if (event.button !== 0 || !event.isPrimary || (event.target as Element).closest("button,.node,.zoom-tools")) return;
    onclear();
    if (!count) return;
    pan = { id: event.pointerId, x: event.clientX - offset.x, y: event.clientY - offset.y };
    viewport?.setPointerCapture(event.pointerId);
  }

  function panEnd(event: PointerEvent) {
    if (pan?.id === event.pointerId) pan = null;
  }

  function reveal(element: HTMLElement) {
    if (!viewport || moving || pan || (automatic && diagram?.getAnimations().length)) return;
    const area = viewport.getBoundingClientRect();
    const rect = element.getBoundingClientRect();
    if (rect.left >= area.left && rect.right <= area.right && rect.top >= area.top && rect.bottom <= area.bottom) return;
    automatic = false;
    offset = roundPoint({
      x: offset.x + area.left + (area.width - rect.width) / 2 - rect.left,
      y: offset.y + area.top + (area.height - rect.height) / 2 - rect.top,
    });
  }

  export async function focusNode(id: string) {
    await tick();
    viewport?.querySelector<HTMLElement>('[data-workflow-task="' + CSS.escape(id) + '"]')?.focus();
  }

  export async function focusPort(id: string) {
    await tick();
    viewport?.querySelector<HTMLElement>('[data-workflow-port="' + CSS.escape(id) + '"]')?.focus();
  }

  function startMove(event: PointerEvent, id: string) {
    movedByPointer = false;
    if (locked || linkingFrom || event.button !== 0 || !event.isPrimary) return;
    const origin = atPoint(event.clientX, event.clientY);
    if (!origin) return;
    const point = nodes[id];
    moving = {
      id, pointerId: event.pointerId, start: { x: event.clientX, y: event.clientY },
      offset: { x: origin.x - point.x, y: origin.y - point.y }, point: null,
    };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function trackPointer(event: PointerEvent) {
    if (pan?.id === event.pointerId) {
      automatic = false;
      offset = { x: event.clientX - pan.x, y: event.clientY - pan.y };
    } else if (moving && event.pointerId === moving.pointerId) {
      if (!moving.point && Math.hypot(event.clientX - moving.start.x, event.clientY - moving.start.y) < 5) return;
      const point = atPoint(event.clientX, event.clientY);
      if (point) {
        moving.point = roundPoint({ x: point.x - moving.offset.x, y: point.y - moving.offset.y });
      }
    } else if (linkingFrom) {
      pointer = atPoint(event.clientX, event.clientY);
      hoveredTarget = (event.target as Element).closest<HTMLElement>("[data-node-id]")?.dataset.nodeId ?? null;
    }
  }

  function finishMove(event: PointerEvent, commit: boolean) {
    if (!moving || event.pointerId !== moving.pointerId) return;
    const result = moving;
    moving = null;
    if (commit && result.point) {
      automatic = false;
      movedByPointer = true;
      onmove(result.id, result.point);
    }
  }

  function activateNode(event: MouseEvent, id: string) {
    if (movedByPointer && event.detail > 0) {
      movedByPointer = false;
      return;
    }
    onselect(id);
  }

  function keyboardMove(event: KeyboardEvent, id: string) {
    if (locked || linkingFrom) return;
    const offsets: Record<string, [number, number]> = {
      ArrowLeft: [-16, 0], ArrowRight: [16, 0], ArrowUp: [0, -16], ArrowDown: [0, 16],
    };
    if (!Object.hasOwn(offsets, event.key)) return;
    event.preventDefault();
    const [x, y] = offsets[event.key];
    automatic = false;
    onmove(id, roundPoint({ x: nodes[id].x + x, y: nodes[id].y + y }));
    const element = event.currentTarget as HTMLElement;
    void tick().then(() => reveal(element));
  }

  function handleDragOver(event: DragEvent) {
    if (locked || !event.dataTransfer?.types.includes(WORKFLOW_DRAG_TYPE)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    htmlDrag = true;
  }

  function handleDrop(event: DragEvent) {
    if (locked || !event.dataTransfer?.types.includes(WORKFLOW_DRAG_TYPE)) return;
    event.preventDefault();
    htmlDrag = false;
    const point = dropPoint(event.clientX, event.clientY, true);
    if (point) onadd(event.dataTransfer.getData(WORKFLOW_DRAG_TYPE), point);
  }

  function connect(event: MouseEvent, id: string) {
    pointer = null;
    hoveredTarget = null;
    onconnect(id, event.detail === 0);
  }
</script>

<div
  class="viewport"
  class:panning={!!pan}
  onpointerdown={panStart}
  onpointerup={panEnd}
  onpointercancel={panEnd}
  onlostpointercapture={panEnd}
  onfocusin={(event) => { if (event.target instanceof HTMLButtonElement) reveal(event.target); }}
  onwheel={wheel}
  class:drop-active={!!preview || htmlDrag}
  class:linking={!!linkingFrom}
  role="region"
  aria-label="脚本编排画布"
  bind:this={viewport}
  bind:clientWidth={viewWidth}
  bind:clientHeight={viewHeight}
  onpointermove={trackPointer}
  ondragover={handleDragOver}
  ondragleave={(event) => { if (!viewport?.contains(event.relatedTarget as Node | null)) htmlDrag = false; }}
  ondrop={handleDrop}
>
  {#if !count && !preview}
    <div class="empty-board">
      <div class="constellation">
        <span><Icon name="terminal" size={24} /></span>
        <svg width="66" height="56" viewBox="0 0 66 56" fill="none" aria-hidden="true">
          <path d="M0 28H19C36 28 30 7 47 7H66M19 28C36 28 30 49 47 49H66" stroke="currentColor" stroke-width="1.6"/>
        </svg>
        <span><Icon name="clock" size={18}/></span>
        <span><Icon name="activity" size={18}/></span>
      </div>
      <strong>从脚本库点选或拖入脚本</strong>
    </div>
  {/if}
  <div class="stage">
    <div class="diagram" class:centering={automatic && !moving && !pan && !trayDrag} bind:this={diagram} style:transform={"translate(" + offset.x + "px," + offset.y + "px) scale(" + zoom + ")"}>
      <svg class="wires" width="1" height="1" aria-hidden="true">
        <defs>
          <marker id="rook-wire-arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto" markerUnits="userSpaceOnUse">
            <path d="M1 1 7 4 1 7" fill="none" stroke="var(--primary)" stroke-width="1.5" />
          </marker>
          <marker id="rook-wire-ready" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto" markerUnits="userSpaceOnUse">
            <path d="M1 1 7 4 1 7" fill="none" stroke="var(--ink-muted)" stroke-width="1.5" />
          </marker>
        </defs>
        {#each routes as {link, d} (link.id)}
          <path class="wire" class:ready={link.kind === "ready"} class:active={link.id === selectedLinkId}
            {d}
            marker-end={link.kind === "ready" ? "url(#rook-wire-ready)" : "url(#rook-wire-arrow)"} />
        {/each}
        {#if linkPoint && cursorEnd}
          <path class="wire draft-wire" d={wirePath(outlet(linkPoint), cursorEnd)} marker-end="url(#rook-wire-arrow)" />
        {/if}
      </svg>
      {#each routes as {link, x, y} (link.id)}
        {@const source = taskById.get(link.source)}
        {@const target = taskById.get(link.target)}
        {@const label = (source?.name || link.source) + " → " + (target?.name || link.target) + "，" + linkLabel[link.kind]}
        <button type="button" class="wire-label" class:wire-selected={link.id === selectedLinkId}
          style:left={x + "px"} style:top={y + "px"}
          aria-label={label} title={label} aria-pressed={link.id === selectedLinkId} onclick={() => onselectlink(link)}>
          {shortLinkLabel[link.kind]}
        </button>
      {/each}
      {#each Object.keys(nodes) as id (id)}
        {@const task = taskById.get(id)}
        {@const point = pointOf(id)}
        {#if task}
          {@const status = displayStatus(task)}
          {@const statusLabel = displayStatusLabel[status] ?? status}
          {@const name = task.name || id}
          <div class="node" class:selected={selectedId === id} class:source={linkingFrom === id}
            class:candidate={candidates.has(id)} class:moving={moving?.id === id && !!moving.point}
            data-node-id={id} style:left={point.x + "px"} style:top={point.y + "px"} style:width={NODE_WIDTH + "px"}
            style:height={NODE_HEIGHT + "px"}>
            <button type="button" class="node-face" data-workflow-task={id}
              aria-label={name + "，" + statusLabel} aria-pressed={selectedId === id} title={name}
              onpointerdown={(event) => startMove(event, id)}
              onpointerup={(event) => finishMove(event, true)}
              onpointercancel={(event) => finishMove(event, false)}
              onlostpointercapture={(event) => finishMove(event, false)}
              onkeydown={(event) => keyboardMove(event, id)}
              onclick={(event) => activateNode(event, id)}>
              <ScriptIcon engine={engineLabel(task)} compact />
              <span class="node-copy">
                <strong>{name}</strong>
                <span class={"node-status tone-" + statusTone(status)}>{statusLabel}</span>
              </span>
            </button>
            <button type="button" class="port" data-workflow-port={id} disabled={locked}
              aria-label={"从 " + name + " 添加连接"} aria-pressed={linkingFrom === id}
              title="添加连接" onclick={(event) => connect(event, id)}>
              <span><Icon name="plus" size={15} /></span>
            </button>
          </div>
        {/if}
      {/each}
      {#if preview && trayDrag}
        <div class="drag-preview" aria-hidden="true" style:left={preview.x + "px"} style:top={preview.y + "px"}
          style:width={NODE_WIDTH + "px"} style:height={NODE_HEIGHT + "px"}>
          {taskById.get(trayDrag.id)?.name || trayDrag.id}
        </div>
      {/if}
    </div>
  </div>
  {#if count}
    <div class="zoom-tools" role="group" aria-label="画布缩放">
      <button type="button" aria-label="缩小" title="缩小" disabled={zoom <= .4} onclick={() => zoomTo(zoom - .1)}><Icon name="minus" size={16}/></button>
      <button type="button" class="percent" title="恢复原始大小" onclick={() => zoomTo(1)}>{Math.round(zoom * 100)}%</button>
      <button type="button" aria-label="放大" title="放大" disabled={zoom >= 1.6} onclick={() => zoomTo(zoom + .1)}><Icon name="plus" size={16}/></button>
      <button type="button" class="fit" aria-label="适应画布" title="适应画布" onclick={fit}><Icon name="fit" size={16}/></button>
    </div>
  {/if}
</div>

<style>
  .viewport {
    position: relative; isolation: isolate; flex: 1; min-width: 0; min-height: 230px;
    overflow: clip; overscroll-behavior: contain; border-radius: 18px; touch-action: none;
    background:
      radial-gradient(circle, color-mix(in srgb, var(--ink-faint) 20%, transparent) .8px, transparent 1px) center / 24px 24px,
      linear-gradient(130deg, var(--card-inset), var(--surface-2));
    cursor: grab;
  }
  .viewport.drop-active { outline: 2px dashed var(--primary); outline-offset: -2px; }
  .viewport.linking, .linking .node-face { cursor: crosshair; }
  .viewport.panning, .moving .node-face { cursor: grabbing; }
  .stage { position: absolute; inset: 0; }
  .diagram { position: absolute; top: 0; left: 0; transform-origin: 0 0; }
  .diagram.centering { transition: transform .22s var(--ease); }
  .wires { position: absolute; inset: 0; overflow: visible; pointer-events: none; }
  .wire { fill: none; stroke: color-mix(in srgb,var(--primary) 66%,var(--surface)); stroke-width: 1.8; }
  .wire.ready { stroke: var(--line-strong); stroke-dasharray: 5 4; }
  .wire.active { stroke-width: 2.5; stroke: var(--primary); }
  .wire.draft-wire { stroke-dasharray: 5 4; stroke: var(--primary); animation: drawing .75s linear infinite; }
  @keyframes drawing { to { stroke-dashoffset: -18; } }

  .empty-board {
    position: absolute; inset: 0; display: grid; place-content: center; justify-items: center;
    gap: 20px; text-align: center; pointer-events: none; color: var(--ink-muted);
  }
  .empty-board strong { font-size: 14px; font-weight: 500; }
  .constellation {
    display: grid; grid-template-columns: 48px 66px 35px; gap: 7px 0; align-items: center;
    color: var(--line-strong);
  }
  .constellation span {
    display: grid; place-content: center; aspect-ratio: 1; background: var(--surface);
    color: var(--primary); border-radius: 11px; box-shadow: var(--window-glow);
  }
  .constellation span:first-child, .constellation > svg { grid-row: 1 / 3; }
  .constellation span:first-child { background: var(--action); color: var(--on-primary); border-radius: 14px; }
  .wire-label {
    position: absolute; z-index: 1; padding: 2px 5px;
    transform: translate(-50%, -50%); border: 0; border-radius: 8px;
    background: var(--card-inset); color: var(--ink-muted); font-size: 12px; cursor: pointer;
    white-space: nowrap; transition: background var(--dur-fast), color var(--dur-fast);
  }
  .wire-label:hover, .wire-selected { background: var(--surface); color: var(--primary); box-shadow: var(--shadow-1); }

  .node {
    position: absolute; z-index: 2; border-radius: 16px; background: var(--surface);
    box-shadow: 0 1px 3px #223f7510, 0 6px 18px #213c7610;
    transition: box-shadow var(--dur-fast) var(--ease), opacity var(--dur-fast);
    animation: materialize var(--dur-base) var(--ease);
  }
  @keyframes materialize { from { opacity: .3; scale: .96; } }
  .node:is(:hover, :focus-within) { z-index: 3; box-shadow: 0 8px 24px #283f7d1c; }
  .node.selected, .node.source, .node.candidate:hover, .node.candidate:focus-within {
    box-shadow: 0 0 0 1.5px var(--primary), 0 6px 24px #4060de20;
  }
  .node.candidate { box-shadow: 0 0 0 2px color-mix(in srgb, var(--primary) 48%, transparent); }
  .linking .node:not(.candidate,.source) { opacity: .6; }
  .node.moving { z-index: 4; box-shadow: var(--shadow-2); }
  .node-face {
    display: flex; align-items: center; gap: 10px; width: 100%; height: 100%;
    padding: 8px 15px; border: 0; border-radius: inherit; background: transparent;
    color: var(--ink); text-align: left; cursor: grab; touch-action: none; user-select: none;
  }
  .node-copy { display: grid; flex: 1; min-width: 0; gap: 3px; line-height: 1.4; }
  .node-copy strong, .node-status { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .node-copy strong { font-size: 14px; font-weight: 600; }
  .node-status { font-size: 12px; }
  .port {
    position: absolute; z-index: 1; right: -18px; top: 50%;
    display: grid; width: 36px; height: 36px; place-items: center;
    padding: 0; transform: translateY(-50%); border: 0; border-radius: 50%;
    background: transparent; color: var(--primary); cursor: pointer;
  }
  .port span {
    display: grid; width: 23px; height: 23px; place-items: center;
    background: var(--surface); box-shadow: var(--shadow-2); border-radius: 50%;
    transition: opacity var(--dur-fast), scale var(--dur-base) var(--ease), background var(--dur-fast);
  }
  @media (hover: hover) {
    .node:not(:hover,:focus-within,.selected,.source) .port span { opacity: 0; scale: .65; }
  }
  .port:hover span, .port[aria-pressed="true"] span { background: var(--primary); color: var(--on-primary); }
  .port:disabled { cursor: not-allowed; opacity: .55; }
  .drag-preview {
    position: absolute; z-index: 4; display: grid; place-content: center; padding: 12px;
    overflow: hidden; border: 1px dashed var(--primary); border-radius: 16px;
    background: var(--surface); color: var(--primary); font-weight: 600; text-align: center; pointer-events: none;
  }
  .zoom-tools {
    position: absolute; bottom: 16px; left: 16px; display: flex; align-items: center; padding: 3px;
    border-radius: 11px; color: var(--ink-muted); background: var(--surface); box-shadow: var(--shadow-1); cursor: default;
  }
  .zoom-tools button {
    display: grid; place-items: center; padding: 0; width: 30px; height: 30px; border: 0; border-radius: 8px;
    background: transparent; color: inherit; cursor: pointer;
  }
  .zoom-tools .percent { width: 46px; font-variant-numeric: tabular-nums; font-size: 12px; }
  .zoom-tools button:enabled:hover { color: var(--primary); background: var(--surface-2); }
  .zoom-tools button:disabled { cursor: default; opacity: .4; }
</style>
