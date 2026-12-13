import { appendFileSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";

export function readJson(path) {
  return JSON.parse(readFileSync(path, "utf8"));
}

export function writeJson(path, value) {
  mkdirSync(dirname(path), { recursive: true });
  const temp = path + "." + process.pid + ".tmp";
  writeFileSync(temp, JSON.stringify(value, null, 2) + "\n");
  renameSync(temp, path);
}

export function outputDir(runId) {
  if (!/^r\d+$/.test(runId ?? "")) {
    throw new Error("需要有效的 Rook run_id");
  }
  return join("out", runId);
}

export async function runAction(actions) {
  const context = readJson(process.env.CAMPUS_SENTRY_CONTEXT);
  const { schema, task_id, run_id, attempt, instance_id, action, parent_run_id } = context;
  mkdirSync("out", { recursive: true });
  appendFileSync("out/actions.jsonl", JSON.stringify({ task_id, run_id, action, parent_run_id }) + "\n");

  let result;
  try {
    if (!Object.hasOwn(actions, action)) {
      throw new Error("未知动作 " + action);
    }
    result = await actions[action](context);
  } catch (error) {
    result = { status: "fail", code: "action_error", summary: error.message };
  }
  if (result) {
    writeJson(context.result_path, { schema, run_id, attempt, instance_id, action, ...result });
  }
}
