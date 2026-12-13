import type { TaskKind, TaskSnapshot, TriggerKind, WorkflowCanvasUpdate, WorkflowDraft } from "$lib/api";

export function isReadyService(task: TaskSnapshot, downstream: TaskKind): boolean {
  return task.kind === "service" && (task.healthType === "heartbeat" || (downstream === "job" && task.healthType === "http"));
}

export function isSuccessSource(task: TaskSnapshot, trigger: TriggerKind): boolean {
  return trigger === "after_service_success"
    ? task.kind === "service" && task.healthType === "heartbeat"
    : trigger === "after_success" && task.kind === "job";
}

export function workflowDraftOf(task: TaskSnapshot): WorkflowDraft {
  return {
    triggerKind: task.kind === "job" ? task.trigger.kind : "manual",
    triggerTask: upstream(task),
    triggerEvent: task.trigger.kind === "after_service_success" ? task.trigger.event : null,
    requiresReady: task.requiresReady,
  };
}

export function withWorkflow(task: TaskSnapshot, draft: WorkflowDraft): TaskSnapshot {
  return {
    ...task,
    trigger: { kind: draft.triggerKind, task: draft.triggerTask, event: draft.triggerEvent },
    requiresReady: draft.requiresReady,
  };
}

export function sameWorkflow(left: WorkflowDraft, right: WorkflowDraft): boolean {
  return left.triggerKind === right.triggerKind && left.triggerTask === right.triggerTask
    && left.triggerEvent === right.triggerEvent && left.requiresReady === right.requiresReady;
}

export function workflowUpdatesAfterRemoval(tasks: TaskSnapshot[], removedId: string): WorkflowCanvasUpdate[] {
  return tasks.flatMap((task) => {
    const draft = workflowDraftOf(task);
    const removingTask = task.id === removedId;
    const clearTrigger = draft.triggerTask !== null && (removingTask || draft.triggerTask === removedId);
    const clearReady = draft.requiresReady !== null && (removingTask || draft.requiresReady === removedId);
    if (!clearTrigger && !clearReady) return [];
    if (clearTrigger) {
      draft.triggerKind = "manual";
      draft.triggerTask = null;
      draft.triggerEvent = null;
    }
    if (clearReady) draft.requiresReady = null;
    return [{ taskId: task.id, draft }];
  });
}

function upstream(task: TaskSnapshot): string | null {
  return task.kind === "job" && (task.trigger.kind === "after_success" || task.trigger.kind === "after_service_success")
    ? task.trigger.task : null;
}

function parentsOf(task: TaskSnapshot): string[] {
  return [...new Set([upstream(task), task.requiresReady])].filter((id): id is string => !!id);
}

function dependents(tasks: TaskSnapshot[]): Map<string, TaskSnapshot[]> {
  const children = new Map<string, TaskSnapshot[]>();
  for (const task of tasks) {
    for (const parent of parentsOf(task)) {
      const siblings = children.get(parent) ?? [];
      siblings.push(task);
      children.set(parent, siblings);
    }
  }
  return children;
}

/** 上游候选排除当前任务和它的下游，避免形成环路。 */
export function blockedUpstreamIds(tasks: TaskSnapshot[], taskId: string): Set<string> {
  const children = dependents(tasks);
  const ids = new Set([taskId]);
  for (const id of ids) {
    for (const child of children.get(id) ?? []) ids.add(child.id);
  }
  return ids;
}

export function workflowError(task: TaskSnapshot, draft: WorkflowDraft, tasks: TaskSnapshot[]): string | null {
  const blocked = blockedUpstreamIds(tasks, task.id);
  if (task.kind === "service" && draft.triggerKind !== "manual") return "请在常驻任务的运行设置中选择启动方式。";
  if (draft.triggerKind === "after_success" || draft.triggerKind === "after_service_success") {
    if (!tasks.some((candidate) => candidate.id === draft.triggerTask && isSuccessSource(candidate, draft.triggerKind))) {
      return "请选择成功回执或验证结果的来源。";
    }
    if (draft.triggerKind === "after_service_success" && !/^[a-z][a-z0-9_-]{0,63}$/.test(draft.triggerEvent ?? "")) {
      return "请填写成功事件名，使用小写字母开头的字母、数字、- 或 _。";
    }
  }
  if (draft.triggerKind === "window_enter" && (!task.schedule.enabled || !task.schedule.windows.length)) {
    return "请先在任务详情中启用运行时段。";
  }
  if (draft.requiresReady !== null && !tasks.some((candidate) =>
    candidate.id === draft.requiresReady && isReadyService(candidate, task.kind),
  )) {
    return task.kind === "service" ? "请选择通过心跳上报业务就绪的常驻服务。" : "请选择已配置 HTTP 或心跳检查的服务。";
  }
  if ([draft.triggerTask, draft.requiresReady].some((id) => id !== null && blocked.has(id))) {
    return "这条连接会形成环路，请选择其他上游任务。";
  }
  return null;
}

export const NODE_WIDTH = 176;
export const NODE_HEIGHT = 72;
export const BOARD_INSET = 24;
const MAX_COORDINATE = 24_000;
const COLUMN_GAP = 88;
const COLUMN_STEP = NODE_WIDTH + COLUMN_GAP;
const ROW_STEP = NODE_HEIGHT + 42;

export type WorkflowPoint = { x: number; y: number };
export type BoardNodes = Record<string, WorkflowPoint>;
export type LinkKind = "ready" | "after_success" | "after_service_success";
export type WorkflowLink = { id: string; source: string; target: string; kind: LinkKind };

export const linkLabel: Record<LinkKind, string> = {
  ready: "等待服务就绪",
  after_success: "验证成功后启动",
  after_service_success: "收到成功回执后启动",
};

export function availableLinkKinds(source: TaskSnapshot, target: TaskSnapshot, tasks: TaskSnapshot[]): LinkKind[] {
  if (blockedUpstreamIds(tasks, target.id).has(source.id)) return [];
  const choices: LinkKind[] = [];
  if (isReadyService(source, target.kind)) choices.push("ready");
  if (target.kind === "job" && isSuccessSource(source, "after_success")) choices.push("after_success");
  if (target.kind === "job" && isSuccessSource(source, "after_service_success")) choices.push("after_service_success");
  return choices;
}

export function workflowLinks(tasks: TaskSnapshot[], placed: ReadonlySet<string>): WorkflowLink[] {
  const links: WorkflowLink[] = [];
  for (const task of tasks) {
    if (!placed.has(task.id)) continue;
    const source = upstream(task);
    if (source && placed.has(source)) {
      const kind = task.trigger.kind === "after_service_success" ? "after_service_success" : "after_success";
      links.push({ id: task.id + "/trigger", source, target: task.id, kind });
    }
    if (task.requiresReady && placed.has(task.requiresReady)) {
      links.push({ id: task.id + "/ready", source: task.requiresReady, target: task.id, kind: "ready" });
    }
  }
  return links;
}

export function firstWorkflowNodes(tasks: TaskSnapshot[]): BoardNodes {
  const links = workflowLinks(tasks, new Set(tasks.map((task) => task.id)));
  return arrangeWorkflowNodes(tasks, new Set(links.flatMap((link) => [link.source, link.target])));
}

/** 只排列画布上的任务，保留配置顺序。每个分支独占行，父节点位于分支的中线。 */
export function arrangeWorkflowNodes(tasks: TaskSnapshot[], placed: ReadonlySet<string>): BoardNodes {
  const visible = tasks.filter((task) => placed.has(task.id));
  const ids = new Set(visible.map((task) => task.id));
  const children = dependents(visible);
  const incoming = new Map(visible.map((task) => [
    task.id, parentsOf(task).filter((id) => ids.has(id)).length,
  ]));
  const roots = [...ids].filter((id) => !incoming.get(id) && children.has(id));
  const queue = [...roots];
  const column = new Map(roots.map((id) => [id, 0]));
  // 拓扑遍历时，合流节点只占用最后一层上游的一个分支，避免重复计算空间。
  const branches = new Map<string, string[]>();
  for (const source of queue) {
    const branch: string[] = [];
    for (const { id } of children.get(source) ?? []) {
      const remaining = incoming.get(id)! - 1;
      incoming.set(id, remaining);
      if (remaining) continue;
      column.set(id, column.get(source)! + 1);
      branch.push(id);
      queue.push(id);
    }
    branches.set(source, branch);
  }

  const span = new Map<string, number>();
  for (const id of [...queue].reverse()) {
    const rows = branches.get(id)!.reduce((sum, child) => sum + span.get(child)!, 0);
    span.set(id, Math.max(1, rows));
  }
  const start = new Map<string, number>();
  function stack(group: string[], row: number) {
    for (const id of group) {
      start.set(id, row);
      row += span.get(id)!;
    }
    return row;
  }
  const rows = stack(roots, 0);
  const result = new Map<string, WorkflowPoint>();
  for (const id of queue) {
    const first = start.get(id)!;
    stack(branches.get(id)!, first);
    result.set(id, {
      x: BOARD_INSET + column.get(id)! * COLUMN_STEP,
      y: BOARD_INSET + (first + (span.get(id)! - 1) / 2) * ROW_STEP,
    });
  }

  // 独立任务和配置异常导致无法拓扑排序的节点也要保留。超长图按行换行，避免在边界堆叠。
  const maxColumns = 1 + Math.floor((MAX_COORDINATE - BOARD_INSET) / COLUMN_STEP);
  const maxRows = 1 + Math.floor((MAX_COORDINATE - BOARD_INSET) / ROW_STEP);
  const loose = [...ids].filter((id) => !result.has(id));
  const columns = 3;
  const overflow = rows + Math.ceil(loose.length / columns) > maxRows
    || [...column.values()].some((n) => n >= maxColumns);
  const items = overflow ? [...ids] : loose;
  const width = overflow ? maxColumns : columns;
  items.forEach((id, index) => {
    result.set(id, clampBoardPoint({
      x: BOARD_INSET + (index % width) * COLUMN_STEP,
      y: BOARD_INSET + ((overflow ? 0 : rows) + Math.floor(index / width)) * ROW_STEP,
    }));
  });
  return Object.fromEntries(result);
}

export function clampBoardPoint(point: WorkflowPoint): WorkflowPoint {
  return {
    x: Math.min(MAX_COORDINATE, Math.max(0, Math.round(point.x))),
    y: Math.min(MAX_COORDINATE, Math.max(0, Math.round(point.y))),
  };
}

/** 草稿允许向左或向上拖出原点。保存时按同一个偏移量平移整张图，保持相对位置。 */
export function normalizeBoard(nodes: BoardNodes): BoardNodes {
  let left = 0;
  let top = 0;
  for (const point of Object.values(nodes)) {
    left = Math.min(left, point.x);
    top = Math.min(top, point.y);
  }
  return Object.fromEntries(Object.entries(nodes).map(([id, point]) => [
    id, clampBoardPoint({ x: point.x - left, y: point.y - top }),
  ]));
}

export function nextBoardPoint(nodes: BoardNodes, viewportWidth: number): WorkflowPoint {
  const occupied = Object.values(nodes);
  const columns = Math.max(1, Math.floor((viewportWidth - BOARD_INSET * 2 + COLUMN_GAP) / COLUMN_STEP));
  for (let index = 0; index <= occupied.length * 4 + columns; index += 1) {
    const x = BOARD_INSET + (index % columns) * COLUMN_STEP;
    const y = BOARD_INSET + Math.floor(index / columns) * ROW_STEP;
    if (occupied.every((other) => Math.abs(x - other.x) >= NODE_WIDTH + 36 || Math.abs(y - other.y) >= NODE_HEIGHT + 18)) {
      return clampBoardPoint({ x, y });
    }
  }
  return clampBoardPoint({ x: BOARD_INSET, y: BOARD_INSET + (occupied.length + 1) * ROW_STEP });
}

export function sameBoard(left: BoardNodes, right: BoardNodes): boolean {
  const ids = Object.keys(left);
  return ids.length === Object.keys(right).length && ids.every((id) => {
    return Object.hasOwn(right, id) && left[id].x === right[id].x && left[id].y === right[id].y;
  });
}

export function wirePath(start: WorkflowPoint, end: WorkflowPoint): string {
  const bend = Math.max(34, Math.abs(end.x - start.x) * 0.48);
  return `M ${start.x} ${start.y} C ${start.x + bend} ${start.y} ${end.x - bend} ${end.y} ${end.x} ${end.y}`;
}

/** 逆向连接从卡片外侧绕行，给可点击的连接名称留出位置。 */
export function routeConnection(start: WorkflowPoint, end: WorkflowPoint) {
  const x = (start.x + end.x) / 2;
  const center = (start.y + end.y) / 2;
  if (end.x - start.x >= 40) return { x, y: center, d: wirePath(start, end) };

  const y = Math.abs(end.y - start.y) >= NODE_HEIGHT + 28
    ? center : Math.max(start.y, end.y) + NODE_HEIGHT / 2 + 26;
  const right = start.x + 38;
  const left = end.x - 38;
  const d = [
    `M ${start.x} ${start.y}`,
    `C ${right} ${start.y} ${right} ${y} ${start.x} ${y}`,
    `L ${end.x} ${y}`,
    `C ${left} ${y} ${left} ${end.y} ${end.x} ${end.y}`,
  ].join(" ");
  return { x, y, d };
}
