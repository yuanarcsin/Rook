import type { TaskSnapshot } from "$lib/api";
import { displayStatus, needsAttention } from "./task-utils";

export type ConsoleFilter = "all" | "running" | "attention" | "idle";

export function inGroup(task: TaskSnapshot, group: ConsoleFilter): boolean {
  switch (group) {
    case "all": return true;
    case "attention": return needsAttention(task);
    case "running": return displayStatus(task) === "running";
    case "idle": return displayStatus(task) === "stopped" || displayStatus(task) === "disabled";
  }
}

const filename = (path: string) => path.split(/[\\/]/).pop() ?? "";
const script = /\.(?:[cm]?[jt]s|tsx|pyw?|ps1|vbs|rb|lua|bash|sh|cmd|bat|jar|php)$/i;

/** 只显示入口文件名，避免把访问令牌和参数放进列表。 */
export function entryPoint(task: TaskSnapshot): string {
  const source = task.args.find(arg => !/^[-/][^\\/]*=/.test(arg) && !arg.includes("://") && script.test(arg));
  return filename(source || task.command) || task.id;
}

export function engineLabel(task: TaskSnapshot): string {
  if (task.kind === "job") return "job";
  const command = filename(task.command).toLowerCase().replace(/\.exe$/, "");
  if (/^(python[w\d.]*|py)$/.test(command)) return "py";
  if (/^(node|nodejs|bun|deno)$/.test(command)) return "js";
  if (/^(powershell|pwsh)$/.test(command)) return "ps";
  if (/^(sh|bash|zsh)$/.test(command)) return "sh";
  return "terminal";
}

export function matchesTask(task: TaskSnapshot, query: string): boolean {
  const fields = [task.name, task.id, task.command, task.workingDir, entryPoint(task), task.runtime?.pid];
  const text = fields.join(" ").toLowerCase();
  return query.toLowerCase().trim().split(/\s+/).every(part => text.includes(part));
}

export function clockTime(start: number, now: number): string {
  const seconds = Math.max(0, Math.floor((now - start) / 1000));
  return [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60]
    .map(part => String(part).padStart(2, "0")).join(":");
}
