import { describe, expect, it } from "vitest";
import { scriptFile, suggestTaskId } from "./script-file";
import { blankForm, draftOfForm } from "./task-draft-form";

describe("脚本文件识别", () => {
  it("解析资源管理器复制的带引号路径，空格与中文保留在同一个参数里", () => {
    const path = "D:\\My Tools\\每日报告 V2.PY";
    const file = scriptFile('"' + path + '"', []);
    const draft = draftOfForm({ ...blankForm(), ...file });
    expect(draft).toMatchObject({
      id: "v2", name: "每日报告 V2", command: "python", args: ["-u", path],
      workingDir: "D:\\My Tools",
    });
  });

  it.each([
    ["js", "node", []],
    ["mjs", "node", []],
    ["cjs", "node", []],
    ["ps1", "powershell.exe", ["-NoProfile", "-NonInteractive", "-File"]],
    ["jar", "java", ["-jar"]],
    ["rb", "ruby", []],
    ["pl", "perl", []],
    ["php", "php", []],
    ["lua", "lua", []],
  ] as const)("识别 %s 和盘符根目录", (ext, command, args) => {
    expect(scriptFile("D:/Test." + ext, [])).toMatchObject({
      command, id: "test", args: [...args, "D:\\Test." + ext].join("\n"), workingDir: "D:\\",
    });
  });

  it("程序直接运行，特殊路径转义百分号，保留 UNC 共享目录", () => {
    expect(scriptFile("\\\\server\\data\\%work%\\Agent.EXE", [])).toMatchObject({
      command: "\\\\server\\data\\%%work%%\\Agent.EXE", workingDir: "\\\\server\\data\\%%work%%", args: "",
    });
    expect(scriptFile("D:\\Linux\\backup.sh", [])).toMatchObject({ command: "bash", args: "./backup.sh" });
  });

  it("批处理不把父目录嵌入 cmd，并拒绝 shell 特殊文件名", () => {
    expect(scriptFile("C:\\& tools\\文件 1.bat", [])).toMatchObject({
      command: "cmd.exe", args: "/d\n/v:off\n/c\n.\\文件 1.bat", workingDir: "C:\\& tools",
    });
    expect(() => scriptFile("D:\\test&other.cmd", [])).toThrow("批处理");
    expect(() => scriptFile("\\\\server\\folder\\task.bat", [])).toThrow("批处理");
  });

  it("标识避开设备名与已有任务，并在增加后缀时满足长度约束", () => {
    expect(suggestTaskId("备份", ["script", "script-2"])).toBe("script-3");
    expect(suggestTaskId("COM1", [])).toBe("script");
    expect(suggestTaskId("__Hello world", [])).toBe("hello-world");
    const full = "x".repeat(64);
    expect(suggestTaskId(full + "y", [full])).toBe("x".repeat(62) + "-2");
    expect(Array.from(scriptFile("D:\\" + "文".repeat(80) + ".py", []).name)).toHaveLength(64);
  });

  it.each(["", "task.py", "D:task.py", "D:\\x.js --arg", "D:\\scripts\\", "D:\\task.js\nC:\\tool.exe",
    "D:\\x.exe:other.py", "\\\\.\\pipe\\a.py", "D:\\note.txt"])("不把无效输入或未知类型当成可执行文件 %s", (input) => {
    expect(() => scriptFile(input, [])).toThrow();
  });
});
