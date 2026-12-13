import { listTaskLogs, readTaskLog, type LogFileView, type TaskLogView } from "$lib/api";
import { isStaleResponse, nextRequestSeq, shouldClearLoading, shouldPoll } from "$lib/utils/log-poll";
import { errorMessage } from "$lib/utils/task-utils";

export const CURRENT_LOG = "current.log";

export class LogViewState {
  taskId = $state<string | null>(null);
  fileId = $state<string | null>(null);
  tailLines = $state(200);
  follow = $state(true);
  search = $state("");
  files = $state.raw<LogFileView[]>([]);
  filesError = $state<string | null>(null);
  view = $state.raw<TaskLogView | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);
  missing = $state(false);

  private readSeq = 0;
  private listSeq = 0;
  private polling = false;

  get selectedFile() {
    return this.fileId ?? CURRENT_LOG;
  }

  get isArchive() {
    return this.fileId !== null;
  }

  get live() {
    return shouldPoll(this.follow, this.taskId) && !this.isArchive;
  }

  /** 即使立即回到同一任务，也不接受上次打开时尚未返回的响应。 */
  cancelPending() {
    this.listSeq++;
    this.cancelRead();
  }

  selectTask(id: string | null) {
    if (id === this.taskId) return;
    this.listSeq++;
    this.taskId = id;
    this.files = [];
    this.filesError = null;
    this.search = "";
    this.resetFile(null);
  }

  selectFile(name: string) {
    if (this.selectedFile !== name) this.resetFile(name === CURRENT_LOG ? null : name);
  }

  private cancelRead() {
    this.readSeq++;
    this.loading = false;
    this.polling = false;
  }

  private resetFile(id: string | null) {
    this.cancelRead();
    this.view = null;
    this.error = null;
    this.missing = false;
    this.fileId = id;
    this.follow = true;
  }

  async loadFiles() {
    const id = this.taskId;
    if (!id) return;
    const seq = ++this.listSeq;
    try {
      const list = await listTaskLogs(id);
      if (seq !== this.listSeq) return;
      this.files = list.files;
      this.filesError = null;
      if (this.fileId && !list.files.some((file) => file.id === this.fileId)) {
        this.resetFile(null);
        this.filesError = "归档已移除，已切回当前日志。";
      }
    } catch (failure) {
      if (seq === this.listSeq) this.filesError = errorMessage(failure);
    }
  }

  /** 慢磁盘上的轮询不排队，也不抢占手动读取。暂停后不再替换用户正在看的内容。 */
  async load(silent: boolean) {
    const id = this.taskId;
    if (!id || (silent && (!this.live || this.loading || this.polling))) return;
    const tailLines = this.tailLines;
    const fileId = this.fileId;
    const seq = (this.readSeq = nextRequestSeq(this.readSeq));
    this.polling = silent;
    this.loading = !silent;
    const obsolete = () =>
      isStaleResponse(seq, this.readSeq) || tailLines !== this.tailLines || (silent && !this.live);
    try {
      const next = await readTaskLog(id, { tailLines, fileId });
      if (obsolete()) return;
      // 很多常驻脚本只偶尔写入，内容相同时复用行数组，保留选择和搜索定位。
      const previous = this.view?.lines;
      if (previous && previous.length === next.lines.length && previous.every((line, i) => line === next.lines[i])) {
        this.view = { ...next, lines: previous };
      } else {
        this.view = next;
      }
      this.missing = false;
      this.error = null;
    } catch (failure) {
      if (obsolete()) return;
      this.missing = !this.view && !fileId && typeof failure === "object" && failure !== null
        && "stage" in failure && failure.stage === "log_missing";
      this.error = this.missing ? null : errorMessage(failure);
    } finally {
      if (shouldClearLoading(seq, this.readSeq, silent)) this.loading = false;
      if (seq === this.readSeq) this.polling = false;
    }
  }

  async refresh() {
    await Promise.all([this.load(false), this.loadFiles()]);
  }
}
