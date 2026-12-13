import { join } from "node:path";
import { outputDir, readJson, runAction, writeJson } from "./action.mjs";

const baseUrl = process.env.ROOK_CHAIN_URL ?? "http://127.0.0.1:8765";
const ok = { status: "ok" };

async function source(path) {
  const response = await fetch(new URL(path, baseUrl), { signal: AbortSignal.timeout(3000) });
  if (!response.ok) {
    throw new Error(`数据源 ${path} 返回 HTTP ${response.status}`);
  }
  return response.json();
}

await runAction({
  async check_source() {
    await source("/ready");
    const { files, scenario } = await source("/files");
    if (scenario === "missing_receipt") return;
    if (scenario === "skip" || files.length === 0) {
      return { status: "skip", code: "empty_source", summary: "没有待处理记录" };
    }
    return ok;
  },
  async list_files({ run_id }) {
    const { files } = await source("/files");
    writeJson(join(outputDir(run_id), "files.json"), files);
    return ok;
  },
  write_index({ run_id }) {
    const dir = outputDir(run_id);
    const files = readJson(join(dir, "files.json"));
    writeJson(join(dir, "index.json"), { run_id, files, total: files.length });
    return ok;
  },
  async verify_index({ run_id }) {
    const index = readJson(join(outputDir(run_id), "index.json"));
    const { files, scenario } = await source("/files");
    if (scenario === "verify_fail" || index.run_id !== run_id || index.total !== files.length
        || JSON.stringify(index.files) !== JSON.stringify(files)) {
      return { status: "fail", code: "index_mismatch", summary: "落盘清单与源记录不一致" };
    }
    return { status: "ok", code: "index_matches", summary: `清单包含 ${index.total} 项` };
  },
});
