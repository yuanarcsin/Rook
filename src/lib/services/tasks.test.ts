import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot, TaskSnapshot } from "$lib/api";
import { app } from "$lib/state/app.svelte";
import { runBatch, runTaskAction } from "./tasks";
import { startTask } from "$lib/api";

vi.mock("$lib/state/app.svelte", () => ({
  app: {
    taskBusy: {}, taskErrors: {}, tasks: [], snapshot: { configRevision: "first" },
    notifications: [], toasts: [], applySnapshot: vi.fn(), isTaskBusy: () => false,
  },
}));
vi.mock("$lib/api", () => ({ startTask: vi.fn(), restartTask: vi.fn(), stopTask: vi.fn() }));

const task = (id: string) => ({ id, allowedActions: { start: true } }) as TaskSnapshot;

describe("运行命令并发", () => {
  beforeEach(() => {
    vi.mocked(startTask).mockReset();
    app.snapshot = { configRevision: "first" } as Snapshot;
    app.toasts = [];
    app.notifications = [];
  });

  it("启动命令返回前产生的本次运行错误保持未读", async () => {
    const old = { key: 1, taskId: "a", read: false } as typeof app.notifications[number];
    app.notifications = [old];
    app.toasts = [1];
    vi.mocked(startTask).mockImplementation(async id => {
      app.notifications.push({ ...old, key: 2 });
      app.toasts.push(2);
      return { taskId: id, action: "start", snapshot: app.snapshot!, runtime: null };
    });
    await runTaskAction(task("a"), "start");
    expect(app.toasts).toEqual([2]);
    expect(app.notifications.map(n => n.read)).toEqual([true, false]);
  });

  it("排队中发生配置热重载时不会启动改过命令的脚本", async () => {
    const tasks = ["a", "b", "c", "d"].map(task);
    Object.assign(app, { tasks });
    vi.mocked(startTask).mockImplementation(async id => {
      await Promise.resolve();
      app.snapshot!.configRevision = "next";
      return { taskId: id, action: "start", snapshot: app.snapshot!, runtime: null };
    });
    const result = await runBatch("start", tasks, "first");
    expect(result.ok).toBe(3);
    expect(result.failed).toBe(1);
    expect(startTask).not.toHaveBeenCalledWith("d");
  });
});
