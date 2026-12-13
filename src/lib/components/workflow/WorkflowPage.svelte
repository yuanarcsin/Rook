<script module lang="ts">
  import type { WorkflowDraft } from "$lib/api";
  import type { BoardNodes } from "$lib/utils/workflow";

  type TaskEdit = { before: WorkflowDraft; after: WorkflowDraft };
  type BoardEdit = {
    path: string;
    revision: string;
    originalNodes: BoardNodes;
    nodes: BoardNodes;
    taskEdits: Record<string, TaskEdit>;
  };

  // 导航到详情页时保留当前会话内的草稿。
  let boardEdit = $state<BoardEdit | null>(null);
</script>

<script lang="ts">
  import { onMount, tick, untrack, type Snippet } from "svelte";
  import { saveWorkflowCanvas, type TaskSnapshot, type WorkflowCanvasUpdate } from "$lib/api";
  import { reloadFromDisk } from "$lib/services/config";
  import { app } from "$lib/state/app.svelte";
  import { hasModal } from "$lib/utils/modal-stack";
  import { errorMessage, runTriggerLabel } from "$lib/utils/task-utils";
  import {
    arrangeWorkflowNodes, normalizeBoard, availableLinkKinds, firstWorkflowNodes, linkLabel, nextBoardPoint, sameBoard, sameWorkflow,
    withWorkflow, workflowDraftOf, workflowError, workflowLinks, workflowUpdatesAfterRemoval,
    type LinkKind, type WorkflowLink, type WorkflowPoint,
  } from "$lib/utils/workflow";
  import GlobalBanners from "../shell/GlobalBanners.svelte";
  import PageHeader from "../shell/PageHeader.svelte";
  import Icon from "../ui/Icon.svelte";
  import WorkflowCanvas from "./WorkflowCanvas.svelte";
  import WorkflowTray, { type WorkflowTrayDrag } from "./WorkflowTray.svelte";

  type PendingConnection = {
    source: string;
    target: string;
    options: LinkKind[];
    kind: LinkKind;
    event: string;
  };

  let { library = $bindable() }: { library?: Snippet } = $props();
  let libraryOpen = $state(false);
  let libraryAnchor = $state<HTMLDivElement>();
  let libraryButton = $state<HTMLButtonElement>();

  onMount(() => {
    library = scriptLibrary;
    return () => { library = undefined; };
  });
  $effect(() => {
    if (!app.sidebarCollapsed) libraryOpen = false;
  });

  let canvas = $state<ReturnType<typeof WorkflowCanvas>>();
  let selectedId = $state<string | null>(null);
  let selectedLinkId = $state<string | null>(null);
  let linkingFrom = $state<string | null>(null);
  let pending = $state<PendingConnection | null>(null);
  let trayDrag = $state<WorkflowTrayDrag | null>(null);
  let connectionControl = $state<HTMLSelectElement>();
  let eventInput = $state<HTMLInputElement>();
  let saving = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let conflict = $state(false);
  $effect(() => {
    if (!notice) return;
    const timeout = setTimeout(() => { notice = null; }, 2600);
    return () => clearTimeout(timeout);
  });

  let tasks = $derived(app.tasks);
  let path = $derived(app.snapshot?.configPath ?? "");
  let revision = $derived(app.snapshot?.configRevision ?? "");
  let saved = $derived(app.snapshot?.workflowCanvas);
  let originals = $derived(new Map(tasks.map((task) => [task.id, task])));
  let topology = $derived(JSON.stringify(tasks.map((task) => [task.id, task.trigger.kind, task.trigger.task, task.requiresReady])));
  let startingNodes = $derived.by(() => {
    topology;
    return firstWorkflowNodes(untrack(() => tasks));
  });
  let originalNodes = $derived(saved?.nodes ?? startingNodes);
  let draft = $derived(boardEdit?.path === path ? boardEdit : null);
  let nodes = $derived(Object.fromEntries(Object.entries(draft?.nodes ?? originalNodes).filter(([id]) => originals.has(id))));
  let placed = $derived(new Set(Object.keys(nodes)));
  let displayTasks = $derived(draft ? tasks.map((task) => {
    const edit = Object.hasOwn(draft!.taskEdits, task.id) ? draft!.taskEdits[task.id] : null;
    return edit ? withWorkflow(task, edit.after) : task;
  }) : tasks);
  let taskById = $derived(new Map(displayTasks.map((task) => [task.id, task])));
  let links = $derived(workflowLinks(displayTasks, placed));
  let selected = $derived(selectedId && placed.has(selectedId) ? taskById.get(selectedId) ?? null : null);
  let selectedLink = $derived(links.find((link) => link.id === selectedLinkId) ?? null);
  let locked = $derived(saving || app.busy || !revision);
  let candidates = $derived.by(() => {
    const source = linkingFrom && taskById.get(linkingFrom);
    if (!source) return new Set<string>();
    return new Set([...placed].filter((id) => allowedKinds(source.id, id).length > 0));
  });

  $effect(() => {
    const requested = app.workflowTaskId;
    if (requested && originals.has(requested) && revision) {
      untrack(() => {
        app.workflowTaskId = null;
        if (placed.has(requested)) {
          selectNode(requested);
          void canvas?.focusNode(requested);
        } else {
          addNode(requested);
        }
      });
    }
  });

  function nameOf(id: string): string {
    return taskById.get(id)?.name || id;
  }

  function baseEdit(): BoardEdit {
    return { path, revision, originalNodes, nodes: originalNodes, taskEdits: {} };
  }

  function updateBoard(next: BoardEdit) {
    boardEdit = sameBoard(next.originalNodes, next.nodes) && !Object.keys(next.taskEdits).length ? null : next;
    error = null;
    notice = null;
    conflict = false;
  }

  function locate(id: string) {
    libraryOpen = false;
    selectNode(id);
    void canvas?.focusNode(id);
  }

  function clearSelection() {
    if (pending || linkingFrom) cancelConnection();
    selectedId = selectedLinkId = null;
    if (!conflict) error = null;
  }

  async function arrange() {
    if (locked || pending || linkingFrom) return;
    const next = arrangeWorkflowNodes(displayTasks, placed);
    if (!sameBoard(next, nodes)) updateBoard({ ...(draft ?? baseEdit()), nodes: next });
    await tick();
    canvas?.fit();
  }

  function addNode(id: string, point?: WorkflowPoint) {
    if (locked || !originals.has(id) || placed.has(id)) return;
    const edit = draft ?? baseEdit();
    libraryOpen = false;
    const position = point ?? nextBoardPoint(normalizeBoard(nodes), canvas?.availableWidth() ?? 480);
    if (!point) {
      const points = Object.values(nodes);
      position.x += Math.min(0, ...points.map(point => point.x));
      position.y += Math.min(0, ...points.map(point => point.y));
    }
    updateBoard({ ...edit, nodes: { ...nodes, [id]: position } });
    if (linkingFrom && allowedKinds(linkingFrom, id).length) {
      void canvas?.focusNode(id);
      return;
    }
    selectNode(id);
    void canvas?.focusNode(id);
  }

  function moveNode(id: string, point: WorkflowPoint) {
    if (locked || !placed.has(id)) return;
    const edit = draft ?? baseEdit();
    updateBoard({ ...edit, nodes: { ...nodes, [id]: point } });
    selectedId = id;
    selectedLinkId = null;
  }

  function dropFromTray(drag: WorkflowTrayDrag) {
    const point = canvas?.dropPoint(drag.clientX, drag.clientY, true);
    if (point) addNode(drag.id, point);
  }

  function selectNode(id: string) {
    if (linkingFrom) {
      pickTarget(id);
      return;
    }
    pending = null;
    selectedId = id;
    selectedLinkId = null;
  }

  function selectLink(link: WorkflowLink) {
    cancelConnection();
    selectedId = null;
    selectedLinkId = link.id;
  }

  function removeNode(id: string) {
    if (locked || !placed.has(id)) return;
    const nextNodes = { ...nodes };
    delete nextNodes[id];
    const updates = workflowUpdatesAfterRemoval(displayTasks, id);
    editTasks(updates, nextNodes);
    selectedId = selectedLinkId = null;
    notice = updates.length ? "已移出节点并断开相关连接。" : "已移出节点。";
    void canvas?.focusPort(Object.keys(nextNodes)[0] ?? "");
  }

  function allowedKinds(sourceId: string, targetId: string): LinkKind[] {
    const source = taskById.get(sourceId);
    const target = taskById.get(targetId);
    if (!source || !target) return [];
    return availableLinkKinds(source, target, displayTasks).filter((kind) =>
      kind === "ready" ? target.requiresReady !== sourceId : target.trigger.kind !== kind || target.trigger.task !== sourceId,
    );
  }

  function startConnection(id: string, keyboard: boolean) {
    if (locked) return;
    if (linkingFrom === id) {
      cancelConnection();
      return;
    }
    linkingFrom = id;
    pending = null;
    selectedId = id;
    selectedLinkId = null;
    error = notice = null;
    if (keyboard && candidates.size) void canvas?.focusNode([...candidates][0]);
  }

  function cancelConnection(restoreFocus = false) {
    const source = linkingFrom ?? pending?.source;
    linkingFrom = null;
    pending = null;
    if (restoreFocus && source) void canvas?.focusPort(source);
  }

  function replacesAnother(kind: LinkKind, target: TaskSnapshot): boolean {
    return kind === "ready" ? !!target.requiresReady : target.trigger.kind !== "manual";
  }

  async function pickTarget(id: string) {
    const source = linkingFrom;
    const target = taskById.get(id);
    if (locked || !source || !target) return;
    const options = allowedKinds(source, id);
    const kind = options[0];
    if (!kind) {
      error = "这两个脚本无法建立新连接，请选择高亮脚本。";
      return;
    }
    linkingFrom = null;
    error = null;
    const next = { source, target: id, options, kind, event: "" };
    if (options.length > 1 || kind === "after_service_success" || replacesAnother(kind, target)) {
      pending = next;
      await tick();
      (kind === "after_service_success" && options.length === 1 ? eventInput : connectionControl)?.focus();
      return;
    }
    applyConnection(next);
  }

  function editTasks(updates: WorkflowCanvasUpdate[], nextNodes?: BoardNodes) {
    const edit = draft ?? baseEdit();
    const taskEdits = { ...edit.taskEdits };
    for (const { taskId, draft: after } of updates) {
      const task = originals.get(taskId);
      if (!task) continue;
      const before = Object.hasOwn(taskEdits, taskId) ? taskEdits[taskId].before : workflowDraftOf(task);
      if (sameWorkflow(before, after)) delete taskEdits[taskId];
      else taskEdits[taskId] = { before, after };
    }
    updateBoard({ ...edit, nodes: nextNodes ?? edit.nodes, taskEdits });
  }

  function applyConnection(connection: PendingConnection) {
    if (locked) return;
    const target = taskById.get(connection.target);
    if (!target || !allowedKinds(connection.source, connection.target).includes(connection.kind)) {
      error = "脚本关系已变化。请重新选择要连接的脚本。";
      return;
    }
    const after = workflowDraftOf(target);
    if (connection.kind === "ready") {
      after.requiresReady = connection.source;
    } else {
      after.triggerKind = connection.kind;
      after.triggerTask = connection.source;
      after.triggerEvent = connection.kind === "after_service_success" ? connection.event.trim() : null;
    }
    const issue = workflowError(target, after, displayTasks);
    if (issue) {
      error = issue;
      if (connection.kind === "after_service_success") eventInput?.focus();
      return;
    }
    editTasks([{ taskId: target.id, draft: after }]);
    pending = null;
    selectedId = null;
    selectedLinkId = target.id + (connection.kind === "ready" ? "/ready" : "/trigger");

    void canvas?.focusNode(target.id);
  }

  function disconnect(link: WorkflowLink) {
    const target = taskById.get(link.target);
    if (!target || locked) return;
    const after = workflowDraftOf(target);
    if (link.kind === "ready") after.requiresReady = null;
    else Object.assign(after, { triggerKind: "manual", triggerTask: null, triggerEvent: null });
    editTasks([{ taskId: target.id, draft: after }]);
    selectedLinkId = null;
    selectedId = target.id;

    void canvas?.focusNode(target.id);
  }

  function changeJobTrigger(task: TaskSnapshot, kind: string) {
    if (locked || task.kind !== "job" || (kind !== "manual" && kind !== "window_enter")) return;
    const after: WorkflowDraft = { ...workflowDraftOf(task), triggerKind: kind, triggerTask: null, triggerEvent: null };
    const issue = workflowError(task, after, displayTasks);
    if (issue) {
      error = issue;
      return;
    }
    editTasks([{ taskId: task.id, draft: after }]);
  }

  function discard() {
    boardEdit = null;
    error = null;
    conflict = false;
    cancelConnection();
    clearSelection();
    notice = "已恢复上次保存的编排。";
    void tick().then(() => canvas?.fit());
  }

  function rebase(edit: BoardEdit): BoardEdit | null {
    if (edit.revision === revision) return edit;
    const layoutChanged = !sameBoard(edit.originalNodes, edit.nodes);
    if (layoutChanged && !sameBoard(edit.originalNodes, originalNodes)) return null;
    for (const [id, change] of Object.entries(edit.taskEdits)) {
      const task = originals.get(id);
      if (!task || !sameWorkflow(workflowDraftOf(task), change.before)) return null;
    }
    return { ...edit, revision, originalNodes, nodes: layoutChanged ? edit.nodes : originalNodes };
  }

  async function save() {
    if (!draft || locked || pending || linkingFrom) return;
    const edit = rebase(draft);
    if (!edit) {
      conflict = true;
      error = "磁盘上的编排已改变。草稿仍在，可撤销草稿后查看磁盘版本。";
      return;
    }
    saving = true;
    error = notice = null;
    try {
      const updates = Object.entries(edit.taskEdits).map(([taskId, change]) => ({ taskId, draft: change.after }));
      const visibleNodes = Object.fromEntries(Object.entries(edit.nodes).filter(([id]) => originals.has(id)));
      const normalized = normalizeBoard(visibleNodes);
      const result = await saveWorkflowCanvas({ nodes: normalized }, updates, edit.revision);
      app.applySnapshot(result.snapshot);
      boardEdit = null;
      conflict = false;
      notice = "编排已保存。";
      if (!sameBoard(normalized, visibleNodes)) {
        await tick();
        canvas?.fit();
      }
    } catch (failure) {
      conflict = (failure as { stage?: string } | null)?.stage === "conflict";
      error = conflict ? "配置已改变。重新读取配置后，可继续保存草稿。" : errorMessage(failure);
    } finally {
      saving = false;
    }
  }

  async function reload() {
    if (locked) return;
    try {
      await reloadFromDisk();
      if (!draft) return;
      const refreshed = rebase(draft);
      if (refreshed) {
        boardEdit = refreshed;
        conflict = false;
        error = null;
      } else {
        error = "磁盘上的编排已改变。草稿仍在，可撤销草稿后查看磁盘版本。";
      }
    } catch (failure) {
      error = errorMessage(failure);
    }
  }

  function shortcuts(event: KeyboardEvent) {
    if (hasModal() || app.notificationsOpen || event.defaultPrevented) return;
    if (event.key === "Escape") {
      if (libraryOpen) {
        libraryOpen = false;
        libraryButton?.focus();
      } else if (linkingFrom || pending) {
        cancelConnection(true);
        error = null;
      } else clearSelection();
    }
    if (event.key.toLowerCase() === "s" && (event.ctrlKey || event.metaKey) && draft) {
      event.preventDefault();
      void save();
    }
  }
</script>

<svelte:window onkeydown={shortcuts} onpointerdown={(event) => {
  if (libraryOpen && !libraryAnchor?.contains(event.target as Node)) libraryOpen = false;
}} />

{#snippet scriptLibrary()}
  {#if !app.snapshot?.configError}
    <WorkflowTray {tasks} {placed} {selectedId} onlocate={locate} onadd={addNode}
      ondrag={(drag) => (trayDrag = drag)} ondrop={dropFromTray} />
    {#if !tasks.length}
      <button type="button" class="btn btn-secondary" onclick={() => app.openNewTask()}>新建脚本</button>
    {/if}
  {/if}
{/snippet}

{#snippet actions()}
  {#if !app.snapshot?.configError}
    {#if app.sidebarCollapsed}
      <div class="library-anchor" bind:this={libraryAnchor}>
        <button class="btn btn-secondary open-library" type="button" bind:this={libraryButton}
          aria-label="脚本库" aria-expanded={libraryOpen} onclick={() => libraryOpen = !libraryOpen}>
          <Icon name="plus" size={16}/> 脚本库
        </button>
        {#if libraryOpen}
          <aside class="library" class:dragging={!!trayDrag}>{@render scriptLibrary()}</aside>
        {/if}
      </div>
    {/if}
    {#if placed.size > 1}
      <button class="btn btn-ghost arrange" type="button" disabled={locked || !!pending || !!linkingFrom}
        title="按脚本依赖自动排列" aria-label="自动排列" onclick={arrange}>
        <Icon name="arrange" size={17}/><span>自动排列</span>
      </button>
    {/if}
    {#if draft}
      <button type="button" class="btn btn-ghost" disabled={locked} onclick={discard}>撤销修改</button>
      <button type="button" class="btn btn-primary" disabled={locked || !!pending || !!linkingFrom}
        aria-keyshortcuts="Control+S Meta+S" title="保存编排 (Ctrl+S)" onclick={() => void save()}>
        {saving ? "保存中…" : "保存编排"}
      </button>
    {/if}
  {/if}
{/snippet}

<div class="page workflow-page">
  <PageHeader title="脚本编排" {actions} />
  <GlobalBanners />
  {#if !app.snapshot?.configError}
    <div class="board">
      <WorkflowCanvas onclear={clearSelection} bind:this={canvas} {tasks} {nodes} {links} {selectedId} {selectedLinkId}
          {linkingFrom} {candidates} {trayDrag} {locked}
          onselect={selectNode} onconnect={startConnection} onselectlink={selectLink}
          onmove={moveNode} onadd={addNode} />
      {#if pending || linkingFrom || selectedLink || selected || error || notice}
        <div class="board-footer">
          {#if pending}
            <form class="connection" onsubmit={(event) => { event.preventDefault(); if (pending) applyConnection(pending); }}>
              <p class="connection-path">{nameOf(pending.source)} <span aria-hidden="true">→</span> {nameOf(pending.target)}</p>
              <label class="connection-field">
                <span>连接方式</span>
                <select value={pending.kind} bind:this={connectionControl} onchange={(event) => {
                  if (pending) pending.kind = event.currentTarget.value as LinkKind;
                  error = null;
                }}>
                  {#each pending.options as kind (kind)}
                    <option value={kind}>{linkLabel[kind]}</option>
                  {/each}
                </select>
              </label>
              {#if pending.kind === "after_service_success"}
                <label class="connection-field">
                  <span>成功事件名</span>
                  <input type="text" bind:value={pending.event} bind:this={eventInput} maxlength="64"
                    aria-invalid={!!error} aria-describedby={error ? "workflow-feedback" : undefined}
                    oninput={() => (error = null)} spellcheck="false" placeholder="例如 task_succeeded" />
                </label>
              {/if}
              <div class="footer-actions">
                <button type="button" class="btn btn-ghost" onclick={() => { cancelConnection(true); error = null; }}>取消</button>
                <button type="submit" class="btn btn-secondary" disabled={locked}>
                  {taskById.has(pending.target) && replacesAnother(pending.kind, taskById.get(pending.target)!) ? "替换现有连接或触发方式" : "添加连接"}
                </button>
              </div>
            </form>
          {:else if linkingFrom}
            <div class="footer-line">
              <p role="status">{candidates.size ? "请选择接在「" + nameOf(linkingFrom) + "」之后的脚本。" : "没有可连接的目标，可从脚本库添加。"}</p>
              <button type="button" class="btn btn-ghost" onclick={() => { cancelConnection(true); error = null; }}>取消连线</button>
            </div>
          {:else if selectedLink}
            <div class="footer-line">
              <p><strong>{nameOf(selectedLink.source)} → {nameOf(selectedLink.target)}</strong><br />{linkLabel[selectedLink.kind]}</p>
              <button type="button" class="btn btn-ghost" disabled={locked} onclick={() => disconnect(selectedLink!)}>断开连接</button>
            </div>
          {:else if selected}
            <div class="footer-line">
              <p><strong>{selected.name || selected.id}</strong> · {selected.kind === "job" ? "分阶段任务" : selected.restartMode === "never" ? "运行一次" : "常驻运行"}</p>
              {#if selected.kind === "job"}
                <label class="inline-field">
                  <span>触发方式</span>
                  <select value={selected.trigger.kind} disabled={locked} onchange={(event) => {
                    if (selected) changeJobTrigger(selected, event.currentTarget.value);
                  }}>
                    <option value="manual">{runTriggerLabel.manual}</option>
                    <option value="window_enter" disabled={!selected.schedule.enabled || !selected.schedule.windows.length}>
                      {runTriggerLabel.window_enter}
                    </option>
                    {#if selected.trigger.kind === "after_success" || selected.trigger.kind === "after_service_success"}
                      <option value={selected.trigger.kind}>{runTriggerLabel[selected.trigger.kind]}</option>
                    {/if}
                  </select>
                </label>
              {/if}
              <div class="footer-actions">
                <button type="button" class="btn btn-ghost" disabled={locked} onclick={() => app.openTask(selected!.id)}>脚本详情</button>
                <button type="button" class="btn btn-ghost" disabled={locked} title="移出节点并断开相关连接" onclick={() => removeNode(selected!.id)}>移出画布</button>
              </div>
            </div>
          {/if}
          {#if error || notice}
            <div class="feedback">
              {#if error}
                <p id="workflow-feedback" class="field-error" role="alert">{error}</p>
                {#if conflict}<button type="button" class="btn btn-secondary" disabled={locked} onclick={() => void reload()}>重新读取配置</button>{/if}
              {:else}
                <p role="status">{notice}</p>
              {/if}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .workflow-page {
    display: flex;
    flex-direction: column;
    max-width: none;
    padding-bottom: var(--s-4);
  }

  .workflow-page :global(.page-head) { min-height: 38px; margin-bottom: 18px; }
  .workflow-page :global(.head-actions) { gap: 5px; }
  .library-anchor { position: relative; }
  .library {
    position: absolute; z-index: 8; inset: calc(100% + 8px) 0 auto auto;
    display: flex; flex-direction: column; gap: 8px; width: 238px; max-height: min(420px, 58vh);
    padding: 12px; background: var(--surface); border-radius: var(--r-md); box-shadow: var(--shadow-3);
    transition: opacity var(--dur-fast);
  }
  .library.dragging { opacity: .08; }
  .board {
    flex: 1; display: flex; flex-direction: column; min-height: 280px; min-width: 0;
  }
  .board-footer { padding: 10px 2px 0; color: var(--ink-muted); font-size: 13px; }
  .footer-line, .feedback {
    display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: var(--s-2);
  }
  .footer-line strong, .connection-path { color: var(--ink); font-weight: 600; }
  .footer-line p, .connection-path { overflow-wrap: anywhere; }
  .footer-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-1);
  }

  .connection { display: flex; flex-wrap: wrap; align-items: flex-end; gap: var(--s-3); }
  .connection-path { flex-basis: 100%; }
  .connection-field { display: grid; gap: var(--s-1); min-width: 0; }
  .connection-field input, .connection-field select { max-width: 100%; }
  .footer-line .inline-field { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); }
  .inline-field select { width: auto; min-height: 34px; color: var(--ink); font-size: 13px; }
  .feedback { margin-top: var(--s-1); }
  .feedback > p { flex: 1; overflow-wrap: anywhere; }

  @media (max-width: 990px) {
    .arrange span { display: none; }
    .workflow-page :global(.head-actions) { gap: 2px; }
    .workflow-page .btn { padding-inline: 9px; font-size: 13px; }
  }
</style>
