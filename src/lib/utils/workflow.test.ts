import { describe, expect, it } from "vitest";
import type { TaskSnapshot } from "$lib/api";
import {
  arrangeWorkflowNodes, firstWorkflowNodes, normalizeBoard,
  NODE_WIDTH, NODE_HEIGHT, routeConnection, type BoardNodes,
} from "./workflow";

function job(id: string, source: string | null = null, requiresReady: string | null = null): TaskSnapshot {
  return {
    id, kind: "job", requiresReady,
    trigger: { kind: source ? "after_success" : "manual", task: source, event: null },
  } as TaskSnapshot;
}

function expectSeparated(nodes: BoardNodes) {
  const points = Object.values(nodes);
  points.forEach(({ x, y }, index) => {
    expect(x).toBeGreaterThanOrEqual(0);
    expect(y).toBeGreaterThanOrEqual(0);
    expect(x).toBeLessThanOrEqual(24_000);
    expect(y).toBeLessThanOrEqual(24_000);
    const overlaps = points.slice(0, index).some((other) =>
      Math.abs(x - other.x) < NODE_WIDTH && Math.abs(y - other.y) < NODE_HEIGHT,
    );
    expect(overlaps).toBe(false);
  });
}

describe("脚本编排布局", () => {
  it("初次打开只放置已连接任务，自动排列保留孤立节点并忽略画布外依赖", () => {
    const tasks = [job("a"), job("b", "a"), job("c", "b"), job("d")];
    expect(Object.keys(firstWorkflowNodes(tasks))).toEqual(["a", "b", "c"]);
    expect(arrangeWorkflowNodes(tasks, new Set())).toEqual({});
    const board = arrangeWorkflowNodes(tasks, new Set(["d", "b", "c", "unknown"]));
    expect(Object.keys(board)).toEqual(["b", "c", "d"]);
    expect(board.b.x).toBeLessThan(board.c.x);
    expect(board.b.y).toBe(board.c.y);
    expectSeparated(board);
  });

  it("祖先居中，对齐同级分支，独立序列不交叠", () => {
    const tasks = [
      job("a"), job("b", "a"), job("c", "b"), job("d", "b"),
      job("e"), job("f", "e"), job("g", "e"),
    ];
    const board = firstWorkflowNodes(tasks);
    expect(board.a.y).toBe(board.b.y);
    expect(board.b.y).toBe((board.c.y + board.d.y) / 2);
    expect(board.d.y - board.c.y).toBe(NODE_HEIGHT + 42);
    expect(board.c.x - board.b.x).toBe(NODE_WIDTH + 88);
    expect(board.f.y).toBeGreaterThan(board.d.y);
    expect(board.e.y).toBe((board.f.y + board.g.y) / 2);
    expectSeparated(board);
  });

  it("合流按最长路径分层，同一上游的两种依赖不重复占位", () => {
    const board = firstWorkflowNodes([job("sink", "b", "a"), job("b", "a", "a"), job("a")]);
    expect(board.a.x).toBeLessThan(board.b.x);
    expect(board.b.x).toBeLessThan(board.sink.x);
    expectSeparated(board);
  });

  it("环路和孤立节点安全排列，结果遵循任务顺序", () => {
    const tasks = [job("c", "a"), job("b", "c"), job("a", "b"), job("d")];
    const board = arrangeWorkflowNodes(tasks, new Set(["d", "a", "b", "c"]));
    expect(Object.keys(board)).toEqual(["c", "b", "a", "d"]);
    expectSeparated(board);
  });

  it("超长链换行后坐标仍然合法", () => {
    const tasks = Array.from({ length: 130 }, (_, i) => job("job" + i, i ? "job" + (i - 1) : null));
    const board = firstWorkflowNodes(tasks);
    expect(Object.keys(board)).toHaveLength(tasks.length);
    expectSeparated(board);
  });
});

describe("保存画布坐标", () => {
  it("跨过左、上边界后整图平移，保留相对距离和草稿", () => {
    const draft = { a: { x: -8, y: 23 }, b: { x: 120, y: -4 } };
    const result = normalizeBoard(draft);
    expect(result).toEqual({ a: { x: 0, y: 27 }, b: { x: 128, y: 0 } });
    expect(draft.a.x).toBe(-8);
    expect(normalizeBoard(result)).toEqual(result);
  });

  it("保留空画布和合法正坐标，越界时截断", () => {
    expect(normalizeBoard({})).toEqual({});
    const nodes = { a: { x: 16, y: 32 }, b: { x: 30_000, y: 128.9 } };
    expect(normalizeBoard(nodes)).toEqual({ a: nodes.a, b: { x: 24_000, y: 129 } });
  });
});

describe("编排连线", () => {
  it("正向分支的标签在曲线中点", () => {
    expect(routeConnection({ x: 100, y: 10 }, { x: 180, y: 70 })).toMatchObject({ x: 140, y: 40 });
  });

  it("反向和纵向连线不把标签压在节点内", () => {
    const reversed = routeConnection({ x: 480, y: 90 }, { x: 20, y: 90 });
    expect(reversed.y).toBeGreaterThan(90 + NODE_HEIGHT / 2);
    expect(routeConnection({ x: 180, y: 36 }, { x: 0, y: 150 }).y).toBe(93);
  });
});
