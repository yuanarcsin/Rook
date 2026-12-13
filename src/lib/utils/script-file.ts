import type { DraftForm } from "./task-draft-form";

type Launch = Pick<DraftForm, "command" | "args" | "workingDir">;
export type ScriptFile = Launch & { path: string; name: string; id: string };

/** 只填表，不把整条命令拼成一个 shell 参数。路径始终是单独的 argv。 */
function interpreter(ext: string, path: string, file: string): [string, ...string[]] {
  switch (ext) {
    case "py": return ["python", "-u", path];
    case "js":
    case "cjs":
    case "mjs": return ["node", path];
    case "ps1": return ["powershell.exe", "-NoProfile", "-NonInteractive", "-File", path];
    case "sh": return ["bash", "./" + file];
    case "jar": return ["java", "-jar", path];
    case "rb": return ["ruby", path];
    case "pl": return ["perl", path];
    case "php": return ["php", path];
    case "lua": return ["lua", path];
    case "exe": return [path];
    case "cmd":
    case "bat":
      // cmd 会再次解析 /c 后面的文本。只传安全的相对文件名，不把父目录交给它。
      if (path.startsWith("\\\\") || !/^[\p{L}\p{M}\p{N} ._-]+$/u.test(file)) {
        throw new Error("批处理请使用本地路径，文件名仅含文字、数字、空格、点、短横线或下划线。");
      }
      return ["cmd.exe", "/d", "/v:off", "/c", ".\\" + file];
    default: throw new Error("无法识别文件类型，请手动填写运行命令。");
  }
}

/** 唯一标识也是 Windows 上的日志目录名，避开系统设备名。 */
export function suggestTaskId(name: string, ids: readonly string[]): string {
  const stem = name.toLowerCase().replace(/[^a-z0-9_-]+/g, "-").replace(/^[-_]+|[-_]+$/g, "");
  const base = !stem || /^(?:con|prn|aux|nul|com\d|lpt\d|constructor)$/.test(stem)
    ? "script"
    : stem.slice(0, 64);
  const used = new Set(ids);
  let id = base;
  for (let index = 2; used.has(id); index++) {
    const suffix = "-" + index;
    id = base.slice(0, 64 - suffix.length) + suffix;
  }
  return id;
}

/** 资源管理器的“复制为路径”带双引号，配置里的字面量 % 需写成 %% 。 */
export function scriptFile(input: string, ids: readonly string[]): ScriptFile {
  const path = input.trim().replace(/^"([^"]+)"$/, "$1").replaceAll("/", "\\");
  if (!/^(?:[a-z]:\\|\\\\[^\\]+\\[^\\]+\\)/i.test(path) || path.startsWith("\\\\.\\") ||
      /[\x00-\x1f"<>|?*]/.test(path) || path.slice(2).includes(":") || path.endsWith("\\")) {
    throw new Error("请输入文件的完整路径，例如 D:\\Scripts\\sync.py。");
  }
  const end = path.lastIndexOf("\\");
  const file = path.slice(end + 1);
  const dot = file.lastIndexOf(".");
  const ext = dot > 0 ? file.slice(dot + 1).toLowerCase() : "";
  const [command, ...args] = interpreter(ext, path, file);
  const name = Array.from(file.slice(0, dot).trim() || file).slice(0, 64).join("");
  const literal = (value: string) => value.replaceAll("%", "%%");
  return {
    path,
    name,
    id: suggestTaskId(name, ids),
    command: literal(command),
    args: args.map(literal).join("\n"),
    workingDir: literal(path.slice(0, end === 2 ? 3 : end)),
  };
}
