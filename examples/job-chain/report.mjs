import { join } from "node:path";
import { outputDir, readJson, runAction, writeJson } from "./action.mjs";

function parentIndex(parentRunId) {
  const index = readJson(join(outputDir(parentRunId), "index.json"));
  if (index.run_id !== parentRunId || index.total !== index.files.length) {
    throw new Error("父运行清单标识或记录数不匹配");
  }
  return index;
}

await runAction({
  read_index({ parent_run_id }) {
    parentIndex(parent_run_id);
    return { status: "ok" };
  },
  build_report({ run_id, parent_run_id }) {
    const { total } = parentIndex(parent_run_id);
    writeJson(join(outputDir(run_id), "report.json"), { run_id, parent_run_id, total });
    return { status: "ok" };
  },
  compare_totals({ run_id, parent_run_id }) {
    const index = parentIndex(parent_run_id);
    const report = readJson(join(outputDir(run_id), "report.json"));
    if (report.run_id !== run_id || report.parent_run_id !== parent_run_id || report.total !== index.total) {
      return { status: "fail", code: "total_mismatch", summary: "日报与父清单不一致" };
    }
    return { status: "ok", code: "totals_match", summary: `日报包含 ${report.total} 项` };
  },
});
