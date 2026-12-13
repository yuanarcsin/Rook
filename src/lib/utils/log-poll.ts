// 日志轮询的纯判定（Svelte/DOM 无关，便于单测）。
//
// 组件只保留定时器、状态赋值与滚动副作用；是否继续轮询、响应是否过期、
// 是否自动滚动都在这里判定，节奏与 LogsTab 原有实现保持一致。

/** 与后端默认值一致：默认最近 200 行、最多 256KB。 */
export const LOG_POLL_MS = 2000;

/** 行数下拉选项。 */
export const TAIL_OPTIONS = [100, 200, 500, 1000];

/** 新的请求序号；异步响应回来时用它丢弃过期结果。 */
export function nextRequestSeq(current: number): number {
  return current + 1;
}

/** 响应/错误是否已被更新的请求取代。 */
export function isStaleResponse(seq: number, current: number): boolean {
  return seq !== current;
}

/** 只有最新一次非静默请求才结束后台的读取中状态。 */
export function shouldClearLoading(
  seq: number,
  current: number,
  silent: boolean,
): boolean {
  return seq === current && !silent;
}

/** 是否应启动轮询：自动刷新开启且选中了任务。 */
export function shouldPoll(autoRefresh: boolean, taskId: string | null): boolean {
  return autoRefresh && taskId !== null;
}

/** 是否应自动滚到底部：跟随开启且已有日志内容。 */
export function shouldAutoScroll(follow: boolean, hasView: boolean): boolean {
  return follow && hasView;
}

/** 未选择时从第一条或最后一条开始，重名或重复行也各自可达。 */
export function nextMatch(index: number, count: number, step: 1 | -1) {
  if (!count) return -1;
  if (index < 0 || index >= count) return step === 1 ? 0 : count - 1;
  return (index + count + step) % count;
}

/** 搜索过滤：空查询返回原数组，大小写不敏感。 */
export function filterLogLines(lines: string[], query: string): string[] {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) {
    return lines;
  }
  return lines.filter((line) => line.toLowerCase().includes(needle));
}

/** 仅弱化已识别的行首时间戳，原样保留输出、缩进和未识别的格式。 */
export function splitLogPrefix(line: string) {
  const time = /^(?:\d{4}-\d{2}-\d{2}[T ])?\d{2}:\d{2}:\d{2}(?:[.,]\d+)?(?:Z|[+-]\d{2}:?\d{2})?\s+/.exec(line)?.[0] ?? "";
  const message = line.slice(time.length);
  const level = /^\[?(error|fatal|exception|warn(?:ing)?)(?:\]|\s|:|$)/i.exec(message)?.[1];
  const tone = !level ? "" : level.toLowerCase().startsWith("warn") ? "warn" : "danger";
  return { time, message, tone };
}
