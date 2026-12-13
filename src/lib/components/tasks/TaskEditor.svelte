<script lang="ts">
  // 业务状态在 state/task-editor.svelte.ts；这里只负责模板与关闭拦截。
  import { onMount } from "svelte";
  import { BRAND } from "$lib/brand";
  import { app } from "$lib/state/app.svelte";
  import { TaskEditorState } from "$lib/state/task-editor.svelte";
  import ScriptSource from "./ScriptSource.svelte";
  import { ELEVATED_NOTICE, nightPolicyLabel } from "$lib/utils/task-utils";
  import ConfirmDialog from "../ui/ConfirmDialog.svelte";
  import Icon from "../ui/Icon.svelte";
  import Overlay from "../ui/Overlay.svelte";

  const editor = new TaskEditorState();
  let confirmDelete = $state(false);
  let confirmDiscard = $state(false);
  let isJob = $derived(editor.form.kind === "job");
  let busy = $derived(editor.loading || editor.saving || editor.deleting);
  let immediate = $derived(editor.mode === "new" && !isJob && editor.form.enabled && editor.runOnCreate);
  let modeChoices = $derived([
    { key: "once", name: "运行一次", hint: "退出后停止" },
    { key: "service", name: "常驻运行", hint: editor.form.restart.mode === "always" ? "退出后自动重启" : "异常退出后重启" },
    { key: "job", name: "分阶段任务", hint: "需要脚本回执" },
  ] as const);

  onMount(() => {
    void editor.load();
  });

  /** 有未保存修改时先确认；未修改直接关闭。 */
  function requestClose() {
    if (editor.saving || editor.deleting) return;
    if (editor.dirty) confirmDiscard = true;
    else app.closeEditor();
  }

  function discardAndClose() {
    confirmDiscard = false;
    app.closeEditor();
  }

  function requestDelete() {
    confirmDelete = true;
  }

  async function confirmDeleteTask() {
    confirmDelete = false;
    await editor.remove();
  }
</script>

{#snippet footer()}
  <div class="editor-footer">
    {#if editor.error || editor.detail}
      <p class="field-error" role="alert">
        {editor.error || editor.detail?.message}
        {#if editor.detail?.line}
          · 第 {editor.detail.line} 行{editor.detail.col ? "，第 " + editor.detail.col + " 列" : ""}
        {/if}
      </p>
    {/if}
    <div class="editor-actions">
      {#if editor.loaded && editor.mode === "edit"}
        <button type="button" class="btn btn-danger" onclick={requestDelete} disabled={busy}>删除脚本</button>
      {:else if editor.loaded && !isJob && editor.form.enabled}
        <label class="check">
          <input type="checkbox" bind:checked={editor.runOnCreate} disabled={busy} />
          创建后立即运行
        </label>
      {/if}
      <span class="grow"></span>
      <button type="button" class="btn btn-ghost" onclick={requestClose} disabled={editor.saving || editor.deleting}>
        取消
      </button>
      {#if !editor.loaded && !editor.loading}
        <button type="button" class="btn btn-primary" onclick={() => void editor.load()}>重试</button>
      {:else if editor.conflict}
        <button type="button" class="btn btn-primary" onclick={() => void editor.reload()} disabled={busy}>
          重新加载
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-primary"
          onclick={() => void editor.save()}
          disabled={busy || (editor.fileMode && !editor.file)}
        >
          {editor.saving ? "保存中…" : editor.mode === "edit" ? "保存修改" : immediate ? "创建并运行" : "创建脚本"}
        </button>
      {/if}
    </div>
  </div>
{/snippet}

<Overlay
  title={editor.mode === "edit" ? "编辑脚本" : "新建脚本"}
  onclose={requestClose}
  footer={footer}
>
  {#if editor.loading}
    <p class="detail-note">读取草稿中…</p>
  {:else if editor.loaded}
    <div class="editor-main" inert={busy}>
      <div>
        <ScriptSource {editor} />
      </div>

      <div class="form-grid identity">
        <label class="field">
          <span>名称</span>
          <input type="text" bind:value={editor.form.name} placeholder="显示名称" />
        </label>
        <label class="field" title="使用小写字母、数字、短横线或下划线，保存后不能更改">
          <span>标识</span>
          <input
            type="text"
            bind:value={editor.form.id}
            readonly={editor.mode === "edit"}
            spellcheck="false"
            maxlength="64"
            placeholder="例如 daily-report"
          />
        </label>
      </div>
      <fieldset class="mode-options">
        <legend>运行方式</legend>
        <div class="mode-items">
          {#each modeChoices as mode (mode.key)}
            <label class:chosen={editor.runMode === mode.key}>
              <input
                type="radio"
                name="run-mode"
                value={mode.key}
                checked={editor.runMode === mode.key}
                onchange={() => editor.selectMode(mode.key)}
              />
              <span>{mode.name}</span>
              <small>{mode.hint}</small>
            </label>
          {/each}
        </div>
      </fieldset>

      {#if isJob}
        <div class="form-section">
          <h3 class="detail-section-title">执行动作</h3>
          <p class="field-hint">触发方式与服务就绪条件在「脚本编排」中设置。</p>
          <div class="form-grid">
            <label class="field">
              <span>前置检查</span>
              <input type="text" bind:value={editor.form.job.precheck} spellcheck="false" maxlength="64" required />
            </label>
            <label class="field">
              <span>验证动作</span>
              <input type="text" bind:value={editor.form.job.verify} spellcheck="false" maxlength="64" required />
            </label>
            <fieldset class="job-steps wide">
              <legend>执行步骤（按顺序运行）</legend>
              {#each editor.form.job.steps as _, index (index)}
                <div class="job-step">
                  <input type="text" bind:value={editor.form.job.steps[index]} aria-label={"步骤 " + (index + 1)} spellcheck="false" maxlength="64" required />
                  <button type="button" class="btn btn-sm btn-ghost" disabled={index === 0} onclick={() => editor.moveStep(index, -1)}>上移</button>
                  <button type="button" class="btn btn-sm btn-ghost" disabled={index === editor.form.job.steps.length - 1} onclick={() => editor.moveStep(index, 1)}>下移</button>
                  <button type="button" class="btn btn-sm btn-ghost" disabled={editor.form.job.steps.length === 1} onclick={() => editor.form.job.steps.splice(index, 1)}>删除</button>
                </div>
              {/each}
              <button type="button" class="btn btn-sm btn-ghost" onclick={() => editor.form.job.steps.push("")}>添加步骤</button>
            </fieldset>
            <label class="field">
              <span>单阶段超时 (ms)</span>
              <input type="text" inputmode="numeric" bind:value={editor.form.job.phaseTimeoutMs} required />
            </label>
          </div>
        </div>
      {/if}

      <details class="details-block">
        <summary>
          高级设置
          <span class="chevron"><Icon name="chevron" size={14} /></span>
        </summary>
        <div class="details-body">
          <div class="form-section">
            <h3 class="detail-section-title">运行环境</h3>
            <div class="form-grid">
              <label class="field">
                <span>夜间策略</span>
                <select bind:value={editor.form.nightPolicy}>
                  <option value="keep">{nightPolicyLabel.keep}</option>
                  {#if isJob}
                    <option value="defer">{nightPolicyLabel.defer}</option>
                  {:else}
                    <option value="light">{nightPolicyLabel.light}</option>
                  {/if}
                </select>
              </label>
              <div class="checks">
                <label class="check" title="禁用后不会自动启动，运行时段也不会拉起">
                  <input type="checkbox" bind:checked={editor.form.enabled} />
                  启用
                </label>
                {#if !isJob}
                  <label class="check" title={"下次启动 " + BRAND.name + " 时生效；启用运行时段后由时段接管"}>
                    <input type="checkbox" bind:checked={editor.form.autoStart} />
                    随应用启动
                  </label>
                {/if}
                <label class="check" title="需要人工处理时在窗口内提示">
                  <input type="checkbox" bind:checked={editor.form.notify} />
                  通知
                </label>
              </div>

              <label class="field" title="ports：逗号分隔">
                <span>端口</span>
                <input type="text" bind:value={editor.form.ports} placeholder="3000, 3001" />
              </label>
              <label class="field" title="env_proxy：传给脚本的代理策略">
                <span>代理</span>
                <select bind:value={editor.form.envProxy}>
                  <option value="bypass_localhost">本机直连</option>
                  <option value="inherit">继承系统</option>
                  <option value="strip">移除代理</option>
                </select>
              </label>
              <label class="field wide" title="env：每行 KEY=VALUE；敏感信息建议由脚本自己保存">
                <span>环境变量</span>
                <textarea bind:value={editor.form.env} rows="4" spellcheck="false"></textarea>
              </label>
              <label class="field wide" title="panel_url：控制台地址，可留空">
                <span>控制台地址</span>
                <input type="text" bind:value={editor.form.panelUrl} placeholder="http://127.0.0.1:3000/" />
              </label>

            </div>
          </div>
          <div class="form-section">
            <h3 class="detail-section-title">健康检查</h3>
            <div class="form-grid">
              <label class="field" title="health.type">
                <span>类型</span>
                <select value={editor.form.health.kind} onchange={(event) => editor.selectHealth(event.currentTarget.value)}>
                  <option value="process">进程存活</option>
                  <option value="http">HTTP 探测</option>
                  <option value="heartbeat">脚本心跳</option>
                </select>
              </label>
              <label class="field" title="health.interval_ms">
                <span>间隔 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.health.intervalMs} />
              </label>
              <label class="field" title="health.timeout_ms">
                <span>超时 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.health.timeoutMs} />
              </label>
              <label class="field" title="health.startup_grace_ms">
                <span>启动宽限 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.health.startupGraceMs} />
              </label>
              <label class="field" title="health.failure_threshold">
                <span>失败阈值</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.health.failureThreshold} />
              </label>
              {#if editor.form.health.kind === "http"}
                <label class="field wide" title="health.url">
                  <span>探测地址</span>
                  <input type="text" bind:value={editor.form.health.url} placeholder="http://127.0.0.1:3000/health" />
                </label>
                <label class="field" title="health.expect_status：逗号分隔">
                  <span>期望状态码</span>
                  <input type="text" bind:value={editor.form.health.expectStatus} placeholder="200" />
                </label>
                <label class="field wide" title="health.expect_body_contains">
                  <span>响应体包含</span>
                  <input type="text" bind:value={editor.form.health.expectBodyContains} />
                </label>
              {:else if editor.form.health.kind === "heartbeat"}
                <label class="field wide" title="health.path：留空使用默认路径">
                  <span>心跳文件</span>
                  <input type="text" bind:value={editor.form.health.path} />
                </label>
                <label class="field" title="health.max_age_ms：heartbeat 必填">
                  <span>最大年龄 (ms)</span>
                  <input type="text" inputmode="numeric" bind:value={editor.form.health.maxAgeMs} />
                </label>
                <label class="field wide" title="health.needs_human_status：逗号分隔">
                  <span>需要人工的状态</span>
                  <input type="text" bind:value={editor.form.health.needsHumanStatus} placeholder="login_required, blocked" />
                </label>
              {:else}
                <p class="field-hint wide">仅检查进程是否存活。</p>
              {/if}
            </div>
          </div>

          {#if !isJob}<div class="form-section">
            <h3 class="detail-section-title">重启策略</h3>
            <div class="form-grid">
              <label class="field" title="restart.mode">
                <span>模式</span>
                <select bind:value={editor.form.restart.mode}>
                  <option value="on-failure">异常退出后重启</option>
                  <option value="always">退出后总是重启</option>
                  <option value="never">从不重启</option>
                </select>
              </label>
              <label class="field" title="restart.initial_delay_ms">
                <span>初始延迟 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.initialDelayMs} />
              </label>
              <label class="field" title="restart.max_delay_ms">
                <span>最大延迟 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.maxDelayMs} />
              </label>
              <label class="field" title="restart.multiplier">
                <span>倍率</span>
                <input type="text" inputmode="decimal" bind:value={editor.form.restart.multiplier} />
              </label>
              <label class="field" title="restart.jitter">
                <span>抖动</span>
                <input type="text" inputmode="decimal" bind:value={editor.form.restart.jitter} />
              </label>
              <label class="field" title="restart.max_consecutive_failures">
                <span>最大连续失败</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.maxConsecutiveFailures} />
              </label>
              <label class="field" title="restart.pause_on_exit_codes：逗号分隔">
                <span>暂停退出码</span>
                <input type="text" bind:value={editor.form.restart.pauseOnExitCodes} />
              </label>
              <label class="field" title="restart.stable_after_ms">
                <span>稳定窗口 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.stableAfterMs} />
              </label>
              <label class="field" title="restart.window_ms：启动窗口长度，0 = 不限">
                <span>启动窗口 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.windowMs} />
              </label>
              <label class="field" title="restart.max_starts_in_window：窗口内最多启动次数，0 = 不限">
                <span>窗口内最多启动</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.restart.maxStartsInWindow} />
              </label>
            </div>
          </div>{/if}

          <div class="form-section">
            <h3 class="detail-section-title">停止</h3>
            <p class="field-hint">优雅停止会等待脚本退出，超过宽限时间后终止进程树。</p>
            <div class="form-grid">
              <label class="field" title="stop.method">
                <span>方式</span>
                <select bind:value={editor.form.stop.method}>
                  <option value="graceful">优雅停止</option>
                  <option value="terminate">立即终止</option>
                </select>
              </label>
              <label class="field" title="stop.grace_ms：100–60000">
                <span>宽限 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.stop.graceMs} />
              </label>
              <label class="field" title="stop.timeout_ms">
                <span>超时 (ms)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.stop.timeoutMs} />
              </label>
            </div>
          </div>

          <div class="form-section">
            <h3 class="detail-section-title">日志</h3>
            <div class="form-grid">
              <label class="field wide" title="logs.dir：留空使用默认目录">
                <span>日志目录</span>
                <input type="text" bind:value={editor.form.logs.dir} />
              </label>
              <label class="field" title="logs.rotation">
                <span>轮转</span>
                <select bind:value={editor.form.logs.rotation}>
                  <option value="size">按大小</option>
                  <option value="daily">按天</option>
                  <option value="none">不轮转</option>
                </select>
              </label>
              <label class="field" title="logs.encoding">
                <span>编码</span>
                <select bind:value={editor.form.logs.encoding}>
                  <option value="auto">自动</option>
                  <option value="utf-8">UTF-8</option>
                  <option value="gb18030">GB18030</option>
                </select>
              </label>
              <label class="field" title="logs.max_file_mb">
                <span>单文件上限 (MB)</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.logs.maxFileMb} />
              </label>
              <label class="field" title="logs.max_files">
                <span>最大文件数</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.logs.maxFiles} />
              </label>
              <label class="field" title="logs.max_days">
                <span>保留天数</span>
                <input type="text" inputmode="numeric" bind:value={editor.form.logs.maxDays} />
              </label>
            </div>
          </div>

          <div class="form-section">
            <h3 class="detail-section-title">电源</h3>
            <div class="form-grid">
              <label class="field" title="power.resume_grace_ms：留空继承全局">
                <span>唤醒宽限 (ms)</span>
                <input
                  type="text"
                  inputmode="numeric"
                  bind:value={editor.form.power.resumeGraceMs}
                  placeholder="留空继承全局"
                />
              </label>
            </div>
          </div>

          {#if editor.form.elevated}
            <div class="form-section">
              <h3 class="detail-section-title">权限</h3>
              <p class="field-hint">{ELEVATED_NOTICE}</p>
              <div class="row">
                <button
                  type="button"
                  class="btn btn-sm btn-ghost"
                  onclick={() => (editor.form.elevated = false)}
                >
                  清除 elevated 标记
                </button>
              </div>
            </div>
          {/if}
        </div>
      </details>
    </div>
  {/if}
</Overlay>

{#if confirmDelete}
  <ConfirmDialog
    title="删除脚本"
    message={"删除「" + editor.taskId + "」会停止运行中的实例并删除配置，不可撤销。日志文件默认保留。"}
    confirmLabel="删除"
    tone="danger"
    busy={editor.deleting}
    onconfirm={() => void confirmDeleteTask()}
    oncancel={() => (confirmDelete = false)}
  />
{/if}

<style>
  .editor-footer {
    width: 100%;
    min-width: 0;
  }

  .editor-footer .field-error {
    margin-bottom: var(--s-3);
    overflow-wrap: anywhere;
    max-height: 12vh;
    overflow: auto;
  }

  .editor-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s-2);
  }

  .editor-main {
    display: flex;
    flex-direction: column;
    gap: var(--s-5);
  }

  .editor-main > .details-block { margin-top: 0; }
  .editor-main > .details-block > summary { width: fit-content; }
  .identity { grid-template-columns: repeat(2, minmax(0, 1fr)); }

  .mode-options {
    min-width: 0;
    margin: 0;
    padding: 0;
    border: none;
  }

  .mode-options legend {
    padding: 0;
    margin-bottom: 6px;
    color: var(--ink-muted);
    font-size: var(--fs-4);
  }

  .mode-items {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: var(--s-2);
  }

  .mode-items label {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: center;
    column-gap: var(--s-2);
    row-gap: 2px;
    padding: var(--s-3);
    border-radius: var(--r-md);
    background: var(--card-inset);
    cursor: pointer;
    transition: background-color var(--dur-fast);
  }

  .mode-items label:hover { background: var(--surface-2); }

  .mode-items label.chosen {
    background: var(--primary-soft);
    color: var(--primary);
  }

  .mode-items input {
    width: 14px;
    height: 14px;
    min-height: 0;
    padding: 0;
    margin: 0;
    cursor: pointer;
    accent-color: var(--primary);
  }

  .mode-items small {
    grid-column: 2;
    color: var(--ink-muted);
    font-size: var(--fs-4);
  }

  @media (max-height: 640px) {
    .editor-main { gap: var(--s-3); }
    .identity input { min-height: 34px; }
    .mode-items label { padding: var(--s-2) var(--s-3); }
    .editor-main > .details-block > summary { padding: 0; }
  }

  .job-steps {
    grid-column: 1 / -1;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  .job-step {
    display: flex;
    align-items: center;
    gap: 0.375rem;
    margin-block: 0.375rem;
  }

  .job-step input {
    flex: 1;
    min-width: 0;
  }
</style>

{#if confirmDiscard}
  <ConfirmDialog
    title="放弃未保存的修改？"
    message="当前表单有未保存的修改，关闭后这些内容会丢失。"
    confirmLabel="放弃修改"
    cancelLabel="继续编辑"
    tone="danger"
    onconfirm={discardAndClose}
    oncancel={() => (confirmDiscard = false)}
  />
{/if}
