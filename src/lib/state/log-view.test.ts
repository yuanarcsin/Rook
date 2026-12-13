import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { listTaskLogs, readTaskLog, type TaskLogFilesView, type TaskLogView } from "$lib/api";
import { CURRENT_LOG, LogViewState } from "./log-view.svelte";

vi.mock("$lib/api", () => ({ listTaskLogs: vi.fn(), readTaskLog: vi.fn() }));

function tail(text: string): TaskLogView {
  return {
    taskId: "alpha", fileId: CURRENT_LOG, path: "alpha/current.log",
    lines: [text], modifiedAt: null, totalBytes: text.length, truncated: false, warning: null,
  };
}

function files(name: string): TaskLogFilesView {
  return {
    taskId: "alpha", currentFileId: CURRENT_LOG,
    files: [{ name, id: name, current: false, modifiedAt: null, size: 10 }],
  };
}

describe("日志异步读取", () => {
  let log: LogViewState;
  beforeEach(() => {
    // 这里仅验证 IPC 的并发时序，纯 TS 测试环境保留字段初值，不模拟视图响应式。
    const initial = <T>(value: T) => value;
    vi.stubGlobal("$state", Object.assign(initial, { raw: initial }));
    log = new LogViewState();
    log.selectTask("alpha");
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.resetAllMocks();
  });

  it("轮询不抢占慢读取，不积压第二个请求", async () => {
    const first = Promise.withResolvers<TaskLogView>();
    vi.mocked(readTaskLog).mockReturnValueOnce(first.promise);
    const loading = log.load(false);
    await log.load(true);
    expect(readTaskLog).toHaveBeenCalledTimes(1);
    expect(log.loading).toBe(true);
    first.resolve(tail("first"));
    await loading;
    expect(log.loading).toBe(false);

    const poll = Promise.withResolvers<TaskLogView>();
    vi.mocked(readTaskLog).mockReturnValueOnce(poll.promise);
    const polling = log.load(true);
    await log.load(true);
    expect(readTaskLog).toHaveBeenCalledTimes(2);
    log.follow = false;
    poll.resolve(tail("late"));
    await polling;
    expect(log.view?.lines).toEqual(["first"]);
  });

  it("切换任务后拒绝旧读取与旧列表，即使切回原任务", async () => {
    const oldRead = Promise.withResolvers<TaskLogView>();
    const oldList = Promise.withResolvers<TaskLogFilesView>();
    vi.mocked(readTaskLog).mockReturnValueOnce(oldRead.promise).mockResolvedValueOnce(tail("new"));
    vi.mocked(listTaskLogs).mockReturnValueOnce(oldList.promise).mockResolvedValueOnce(files("new.log"));
    const previous = log.refresh();
    log.selectTask("beta");
    log.selectTask("alpha");
    await log.refresh();
    oldList.resolve(files("old.log"));
    oldRead.reject(new Error("old error"));
    await previous;
    expect(log.files[0].id).toBe("new.log");
    expect(log.view?.lines).toEqual(["new"]);
    expect(log.error).toBeNull();
    expect(log.loading).toBe(false);
  });

  it("面板关闭或任务移除后即使请求完成也不写回", async () => {
    for (const cancel of [() => log.cancelPending(), () => log.selectTask(null)]) {
      vi.mocked(readTaskLog).mockResolvedValueOnce(tail("late"));
      const reading = log.load(false);
      cancel();
      await reading;
      expect(log.view).toBeNull();
      expect(log.loading).toBe(false);
    }
  });

  it("首次无文件可等待，刷新失败保留现场，恢复后清除错误", async () => {
    vi.mocked(readTaskLog)
      .mockRejectedValueOnce({ stage: "log_missing", message: "not yet created" })
      .mockResolvedValueOnce(tail("first"))
      .mockRejectedValueOnce(new Error("access denied"))
      .mockResolvedValueOnce(tail("next"));
    await log.load(false);
    expect(log.missing).toBe(true);
    expect(log.error).toBeNull();
    await log.load(true);
    expect(log.missing).toBe(false);
    await log.load(true);
    expect(log.view?.lines).toEqual(["first"]);
    expect(log.error).toBe("access denied");
    await log.load(true);
    expect(log.view?.lines).toEqual(["next"]);
    expect(log.error).toBeNull();
  });

  it("切换文件立即清空旧内容，归档不轮询，回到当前日志恢复跟随", async () => {
    vi.mocked(readTaskLog).mockResolvedValueOnce(tail("current"));
    await log.load(false);
    log.follow = false;
    log.selectFile("current.log.1");
    expect(log.view).toBeNull();
    expect(log.live).toBe(false);
    await log.load(true);
    expect(readTaskLog).toHaveBeenCalledTimes(1);
    log.selectFile(CURRENT_LOG);
    expect(log.live).toBe(true);
  });
});
