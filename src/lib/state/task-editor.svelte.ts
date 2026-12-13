// 任务编辑器控制器：表单状态、加载、保存、删除、冲突反馈。
//
// 纯转换/校验在 utils/task-draft-form.ts（可单测）；这里只负责把它们接到
// API、app store 与组件生命周期上，让 Svelte 文件只剩模板与少量事件。

import {
  deleteTask,
  getJobDefaults,
  getTaskDefaults,
  getTaskDraft,
  saveTaskDraft,
  type TaskDraft,
  type TaskDraftError,
  type TaskDraftResult,
} from "$lib/api";
import { currentConfigRevision } from "$lib/services/config";
import { runTaskAction } from "$lib/services/tasks";
import { app } from "$lib/state/app.svelte";
import { scriptFile, type ScriptFile } from "$lib/utils/script-file";
import { errorMessage } from "$lib/utils/task-utils";
import {
  CLEAR_FEEDBACK,
  blankForm,
  draftOfForm,
  failureFeedback,
  formOfDraft,
  writeDraft,
  type DraftForm,
  type DraftWriteIo,
  type EditorFeedback,
} from "$lib/utils/task-draft-form";

export type RunMode = "once" | "service" | "job";

export class TaskEditorState {
  readonly mode = app.editor.mode;
  readonly taskId = app.editor.taskId;
  private readonly initialFile = app.editor.scriptPath;

  loading = $state(true);
  loaded = $state(false);
  saving = $state(false);
  deleting = $state(false);
  revision = $state("");
  form = $state<DraftForm>(blankForm());
  error = $state<string | null>(null);
  detail = $state<TaskDraftError | null>(null);
  conflict = $state(false);
  /** 打开表单时的初始快照；与当前表单不一致即视为有未保存修改。 */
  baseline = $state(JSON.stringify(blankForm()));
  private jobNightPolicy: TaskDraft["nightPolicy"] = "defer";
  fileMode = $state(this.mode === "new");
  fileInput = $state("");
  fileError = $state("");
  file = $state<ScriptFile | null>(null);
  runOnCreate = $state(false);
  private suggested = { name: "", id: "" };

  get dirty(): boolean {
    return Boolean(this.fileInput.trim()) || JSON.stringify(this.form) !== this.baseline;
  }

  /** 更换文件时保留用户已经改过的显示名称与标识，不沿用旧的启动命令。 */
  setFile(input: string) {
    this.fileInput = input;
    this.fileError = "";
    this.file = null;
    if (!this.conflict) this.applyFeedback(CLEAR_FEEDBACK);
    try {
      if (input.trim()) this.file = scriptFile(input, app.tasks.map((task) => task.id));
    } catch (failure) {
      this.fileError = errorMessage(failure);
    }
    const file = this.file;
    for (const key of ["id", "name"] as const) {
      if (!this.form[key] || this.form[key] === this.suggested[key]) {
        this.form[key] = file?.[key] ?? "";
      }
      this.suggested[key] = file?.[key] ?? "";
    }
    this.form.command = file?.command ?? "";
    this.form.args = file?.args ?? "";
    this.form.workingDir = file?.workingDir ?? "";
  }

  toggleSource() {
    // 手动改过的命令无法可靠地反推脚本文件。切换标签不丢内容，选新文件才替换。
    if (!this.fileMode && this.file &&
        (["command", "args", "workingDir"] as const).some((key) => this.file?.[key] !== this.form[key])) {
      this.fileInput = "";
      this.file = null;
    }
    this.fileMode = !this.fileMode;
  }

  applyFeedback(patch: EditorFeedback): void {
    this.error = patch.error;
    this.detail = patch.detail;
    this.conflict = patch.conflict;
  }

  handleFailure(failure: unknown): void {
    this.applyFeedback(failureFeedback(failure));
  }

  /** 读取配置 revision；编辑模式下同时载入草稿（冲突重载也走这里）。 */
  async load(): Promise<void> {
    this.loading = true;
    this.loaded = false;
    this.applyFeedback(CLEAR_FEEDBACK);
    try {
      const [revision, draft, jobDefaults] = await Promise.all([
        currentConfigRevision(),
        this.mode === "edit"
          ? getTaskDraft(this.taskId)
          : getTaskDefaults().catch(() => null),
        getJobDefaults().catch(() => null),
      ]);
      this.revision = revision;
      if (draft !== null) {
        this.form = formOfDraft(draft);
      }
      if (jobDefaults !== null) {
        this.jobNightPolicy = jobDefaults.nightPolicy;
        if (this.form.kind === "service") this.form.job = formOfDraft(jobDefaults).job;
      }
      if (this.mode === "new") {
        // 普通脚本不要求阶段回执。一次启动只执行一次，正常或异常退出都不自动重跑。
        this.form.restart.mode = "never";
        this.form.health.startupGraceMs = "0";
      }
      this.baseline = JSON.stringify(this.form);
      if (this.initialFile) this.setFile(this.initialFile);
      this.loaded = true;
    } catch (failure) {
      this.handleFailure(failure);
    } finally {
      this.loading = false;
    }
  }

  get runMode(): RunMode {
    if (this.form.kind === "job") return "job";
    return this.form.restart.mode === "never" ? "once" : "service";
  }

  selectMode(mode: RunMode) {
    const kind = mode === "job" ? "job" : "service";
    if (this.form.kind !== kind) {
      this.form.kind = kind;
      this.form.nightPolicy = kind === "job" ? this.jobNightPolicy : "keep";
    }
    if (mode === "once") this.form.restart.mode = "never";
    if (mode === "service" && this.form.restart.mode === "never") this.form.restart.mode = "on-failure";
  }

  selectHealth(kind: string) {
    const health = this.form.health;
    if (kind !== "process" && health.kind === "process" && health.startupGraceMs === "0") {
      health.startupGraceMs = blankForm().health.startupGraceMs;
    }
    health.kind = kind;
  }

  moveStep(index: number, offset: number) {
    const steps = [...this.form.job.steps];
    const target = index + offset;
    if (target < 0 || target >= steps.length) return;
    [steps[index], steps[target]] = [steps[target], steps[index]];
    this.form.job.steps = steps;
  }

  /** 冲突后的“重新加载”：编辑模式重读草稿，新建模式只刷新 revision。 */
  async reload(): Promise<void> {
    if (this.loading || this.saving || this.deleting) {
      return;
    }
    if (this.mode === "edit") {
      await this.load();
      return;
    }
    this.loading = true;
    this.applyFeedback(CLEAR_FEEDBACK);
    try {
      this.revision = await currentConfigRevision();
    } catch (failure) {
      this.handleFailure(failure);
    } finally {
      this.loading = false;
    }
  }

  /** 组件的 $state 适配；冲突检测与写入顺序见 writeDraft。 */
  private writeIo(busy: "saving" | "deleting", startId?: string): DraftWriteIo {
    return {
      readRevision: currentConfigRevision,
      currentRevision: () => this.revision,
      setRevision: (value) => (this.revision = value),
      setBusy: (value) => {
        if (busy === "saving") {
          this.saving = value;
        } else {
          this.deleting = value;
        }
      },
      apply: (feedback) => this.applyFeedback(feedback),
      onSaved: (result: TaskDraftResult) => {
        app.applySnapshot(result.snapshot);
        app.closeEditor();
        if (startId) {
          const created = result.snapshot.tasks.find((task) => task.id === startId);
          if (created) {
            app.openTask(startId);
            if (created.allowedActions.start) void runTaskAction(created, "start");
          }
        }
      },
      onFailure: () => {},
    };
  }

  async save(): Promise<void> {
    if (!this.loaded || this.loading || this.saving || this.deleting) {
      return;
    }
    let draft: TaskDraft;
    try {
      if (this.fileMode && !this.file) throw new Error(this.fileError || "请选择文件或填写脚本路径。");
      draft = draftOfForm(this.form);
      if (this.mode === "new" && app.tasks.some((task) => task.id === draft.id)) {
        throw new Error("标识已被其他脚本使用，请换一个。");
      }
    } catch (failure) {
      this.detail = null;
      this.error = errorMessage(failure);
      return;
    }
    const start = this.mode === "new" && this.runOnCreate && draft.enabled && draft.kind === "service";
    const scriptPath = this.fileMode ? this.file?.path : undefined;
    await writeDraft(this.writeIo("saving", start ? draft.id : undefined), (expected) =>
      saveTaskDraft(draft, expected, scriptPath),
    );
  }

  async remove(): Promise<void> {
    if (this.mode !== "edit" || !this.loaded || this.loading || this.saving || this.deleting) {
      return;
    }
    await writeDraft(this.writeIo("deleting"), (expected) =>
      deleteTask(this.taskId, expected),
    );
  }
}
