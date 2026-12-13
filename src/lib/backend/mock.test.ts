import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { draftOfForm, formOfDraft } from "$lib/utils/task-draft-form";
import { waitingText } from "$lib/utils/task-utils";
import { workflowUpdatesAfterRemoval } from "$lib/utils/workflow";

describe("任务运行 mock", () => {
  beforeEach(() => {
    vi.resetModules();
    vi.useFakeTimers();
    vi.setSystemTime(new Date(2026, 10, 25, 4, 0));
  });

  afterEach(() => vi.useRealTimers());

  it("控制台与详情有常驻服务及三种 job 结果", async () => {
    const { mockBackend } = await import("./mock");
    const view = await mockBackend.getSnapshot();
    expect(view.tasks.some((task) => task.kind === "service")).toBe(true);
    expect(view.night).toMatchObject({ mode: "night", waitingJobs: 1 });
    const jobs = view.tasks.filter((task) => task.kind === "job");
    expect(jobs.map((task) => task.run?.close?.outcome ?? task.run?.waitingReason))
      .toEqual(["succeeded", "failed", "night_deferred"]);
    expect(jobs[1].run?.actionResults.at(-1)).toMatchObject({
      action: "compare_totals", phase: "verifying", outcome: "failed",
      summary: "验证 compare_totals 失败，清单 24 项，日报 23 项",
    });
    const waiting = jobs[2].run!;
    expect(waiting.parentRunId).toBe(jobs[0].run?.runId);
    expect(waitingText(waiting)).toBe("夜间延期，今天 07:00 重新检查");
  });

  it("立即运行保留运行 ID 和父运行，重试沿用原运行并可取消", async () => {
    const { mockBackend } = await import("./mock");
    let snapshot = await mockBackend.getSnapshot();
    const waiting = snapshot.tasks.find((task) => task.id === "daily-report")!.run!;
    const runNow = await mockBackend.runTaskNow(waiting.runId);
    expect(runNow).toMatchObject({ runId: waiting.runId, parentRunId: waiting.parentRunId, waitingReason: "queued" });
    await vi.advanceTimersByTimeAsync(2500);
    snapshot = await mockBackend.getSnapshot();
    expect(snapshot.tasks.find((task) => task.id === "daily-report")?.run?.close?.outcome).toBe("succeeded");

    const failed = snapshot.tasks.find((task) => task.id === "inventory-audit")!.run!;
    const retried = await mockBackend.retryRun(failed.runId);
    expect(retried).toMatchObject({ runId: failed.runId, attempt: failed.attempt + 1, parentRunId: failed.parentRunId });
    expect((await mockBackend.cancelRun(retried.runId)).close?.outcome).toBe("cancelled");
    expect((await mockBackend.runTask("inventory")).waitingReason).toBe("night_deferred");
  });

  it("编辑器字段保存后从 mock 后端原样读回", async () => {
    const { mockBackend } = await import("./mock");
    const defaults = await mockBackend.getJobDefaults();
    expect(defaults).toMatchObject({
      kind: "job", nightPolicy: "defer", triggerKind: "manual",
      job: { precheck: "precheck", steps: ["main"], verify: "verify", phaseTimeoutMs: 60_000 },
    });
    const draft = draftOfForm({
      ...formOfDraft(defaults),
      id: "test-report", name: "测试报告", command: "node", workingDir: ".",
      triggerKind: "after_success", triggerTask: "inventory", requiresReady: "ykt-gateway",
    });
    const { configRevision } = await mockBackend.getSnapshot();
    const saved = await mockBackend.saveTaskDraft(draft, configRevision);
    expect(saved.snapshot.tasks.find((task) => task.id === draft.id))
      .toMatchObject({ kind: "job", nightPolicy: "defer", trigger: { kind: "after_success", task: "inventory" } });
    expect(await mockBackend.getTaskDraft(draft.id)).toEqual(draft);
  });

  it("设置页保存自定义的跨午夜时段和开关", async () => {
    const { mockBackend } = await import("./mock");
    const source = await mockBackend.readConfigText();
    const settings = { enabled: true, start: "22:15", end: "06:20" };
    const edited = await mockBackend.saveNightSettings(settings, source.revision);
    expect(edited.snapshot.night).toMatchObject({
      ...settings, mode: "night", nextSwitchAt: new Date(2026, 10, 25, 6, 20).getTime(),
    });
    expect((await mockBackend.readConfigText()).text).toContain('start = "22:15"\nend = "06:20"');
    const result = await mockBackend.saveNightSettings({ ...settings, enabled: false }, edited.revision);
    expect(result.snapshot.night).toMatchObject({ enabled: false, mode: "normal", nextSwitchAt: null });
    await vi.advanceTimersByTimeAsync(2500);
    expect((await mockBackend.getSnapshot()).night.waitingJobs).toBe(0);
  });

  it("保存连线后任务快照和脚本编辑器读到同一关系", async () => {
    const { mockBackend } = await import("./mock");
    const snapshot = await mockBackend.getSnapshot();
    const draft = {
      triggerKind: "after_success" as const, triggerTask: "inventory-audit", triggerEvent: null, requiresReady: "zhs-gateway",
    };
    const before = snapshot.tasks.find((task) => task.id === "daily-report")!;
    const saved = await mockBackend.saveWorkflow(before.id, draft, snapshot.configRevision);
    expect(saved.snapshot.tasks.find((task) => task.id === before.id)).toMatchObject({
      trigger: { kind: draft.triggerKind, task: draft.triggerTask },
      requiresReady: draft.requiresReady,
      job: before.job,
      run: before.run,
    });
    expect(await mockBackend.getTaskDraft(before.id)).toMatchObject(draft);
    await expect(mockBackend.saveWorkflow(before.id, draft, snapshot.configRevision))
      .rejects.toMatchObject({ stage: "conflict" });
  });

  it("保存画布与多条连线，拒绝部分有效的批量环路并保留空画布", async () => {
    const { mockBackend } = await import("./mock");
    const initial = await mockBackend.getSnapshot();
    expect(initial.workflowCanvas).toBeNull();
    const canvas = { nodes: { "daily-report": { x: 0, y: 24_000 } } };
    const after = (taskId: string, parent: string) => ({
      taskId,
      draft: { triggerKind: "after_success" as const, triggerTask: parent, triggerEvent: null, requiresReady: null },
    });
    const update = after("daily-report", "inventory-audit");
    await expect(mockBackend.saveWorkflowCanvas(canvas, [
      update, after("inventory-audit", "daily-report"),
    ], initial.configRevision)).rejects.toMatchObject({ stage: "parse" });
    expect((await mockBackend.getSnapshot()).workflowCanvas).toBeNull();
    expect((await mockBackend.getSnapshot()).configRevision).toBe(initial.configRevision);
    await expect(mockBackend.saveWorkflowCanvas({
      nodes: { "daily-report": { x: 1.1, y: 0 } },
    }, [update], initial.configRevision)).rejects.toMatchObject({ stage: "parse" });
    const saved = await mockBackend.saveWorkflowCanvas(canvas, [update], initial.configRevision);
    expect(saved.snapshot.workflowCanvas).toEqual(canvas);
    expect(await mockBackend.getTaskDraft(update.taskId)).toMatchObject(update.draft);
    expect((await mockBackend.saveWorkflowCanvas(canvas, [update], saved.revision)).changed).toBe(false);
    const emptied = await mockBackend.saveWorkflowCanvas({ nodes: {} }, [], saved.revision);
    expect(emptied.snapshot.workflowCanvas).toEqual({ nodes: {} });
    expect(await mockBackend.getTaskDraft(update.taskId)).toMatchObject(update.draft);
  });

  it("移出节点保存后清除相关的就绪和成功关系，包括未显示的连接", async () => {
    const { mockBackend } = await import("./mock");
    const initial = await mockBackend.getSnapshot();
    const target = "daily-report";
    const original = initial.tasks.find((task) => task.id === target)!;
    const layout = { nodes: { inventory: { x: 24, y: 24 }, [target]: { x: 264, y: 24 } } };
    const saved = await mockBackend.saveWorkflowCanvas(layout, [{
      taskId: target,
      draft: { triggerKind: "after_success", triggerTask: "inventory", triggerEvent: null, requiresReady: "zhs-gateway" },
    }], initial.configRevision);

    const updates = workflowUpdatesAfterRemoval(saved.snapshot.tasks, "inventory");
    const canvas = { nodes: { [target]: layout.nodes[target] } };
    const result = await mockBackend.saveWorkflowCanvas(canvas, updates, saved.revision);
    expect(result.snapshot.workflowCanvas).toEqual(canvas);
    expect(await mockBackend.getTaskDraft("inventory")).toMatchObject({ requiresReady: null });
    expect(await mockBackend.getTaskDraft("inventory-audit")).toMatchObject({ triggerKind: "manual", triggerTask: null });
    expect(await mockBackend.getTaskDraft(target)).toMatchObject({ triggerKind: "manual", triggerTask: null, requiresReady: "zhs-gateway" });
    expect(result.snapshot.tasks.find((task) => task.id === target)?.job).toEqual(original.job);
    expect(result.snapshot.tasks.find((task) => task.id === target)?.run).toMatchObject({
      phase: "closed", waitingReason: null, close: { reason: "skipped(config_changed)" },
    });
  });

  it("解除服务就绪关系后退出等待状态", async () => {
    const { mockBackend } = await import("./mock");
    const initial = await mockBackend.getSnapshot();
    const source = "zhs-gateway";
    const target = "libseat-keeper";
    const layout = { nodes: { [source]: { x: 24, y: 24 }, [target]: { x: 264, y: 24 } } };
    const saved = await mockBackend.saveWorkflowCanvas(layout, [{
      taskId: target,
      draft: { triggerKind: "manual", triggerTask: null, triggerEvent: null, requiresReady: source },
    }], initial.configRevision);
    const waiting = await mockBackend.startTask(target);
    expect(waiting.snapshot.tasks.find((task) => task.id === target)).toMatchObject({ waitingReady: true, displayStatus: "waiting" });

    const updates = workflowUpdatesAfterRemoval(waiting.snapshot.tasks, source);
    const result = await mockBackend.saveWorkflowCanvas({ nodes: { [target]: layout.nodes[target] } }, updates, saved.revision);
    expect(result.snapshot.tasks.find((task) => task.id === target)).toMatchObject({
      requiresReady: null, waitingReady: false, displayStatus: "starting",
    });
    await vi.advanceTimersByTimeAsync(520);
    expect((await mockBackend.getSnapshot()).tasks.find((task) => task.id === target)?.displayStatus).toBe("running");
  });
});
