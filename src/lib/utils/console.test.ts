import { describe, expect, it } from "vitest";
import type { TaskSnapshot } from "$lib/api";
import { clockTime, engineLabel, entryPoint, inGroup, matchesTask } from "./console";

const script = {
  id: "weather", command: "C:\\Tools\\Python.exe", name: "气象采集",
  workingDir: "D:\\demo", args: ["-u", "D:\\demo\\weather.py", "--token=private.py"],
  kind: "service", runtime: { pid: 1024 }, displayStatus: "running", valid: true,
  supervisor: { needsHuman: { active: true }, pausedReason: null },
} as TaskSnapshot;

describe("控制台", () => {
  it("提取文件而不暴露命令行密钥", () => {
    expect(engineLabel(script)).toBe("py");
    expect(entryPoint(script)).toBe("weather.py");
    expect(matchesTask(script, "1024 气象 PYTHON")).toBe(true);
    expect(matchesTask(script, "private")).toBe(false);
    expect(entryPoint({ ...script, args: ["--token=private.py"] })).toBe("Python.exe");
  });

  it("进程活着仍然可以需要人工处理", () => {
    expect(inGroup(script, "running")).toBe(true);
    expect(inGroup(script, "attention")).toBe(true);
    expect(inGroup(script, "idle")).toBe(false);
  });

  it("运行超过一天和系统时间回拨", () => {
    expect(clockTime(0, 123 * 3_600_000 + 61_200)).toBe("123:01:01");
    expect(clockTime(10_000, 0)).toBe("00:00:00");
  });
});
