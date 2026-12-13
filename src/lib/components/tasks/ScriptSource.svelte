<script lang="ts">
  import { onMount, tick } from "svelte";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { pickScriptFile } from "$lib/api";
  import { isMockMode } from "$lib/backend";
  import type { TaskEditorState } from "$lib/state/task-editor.svelte";
  import { topModalContains } from "$lib/utils/modal-stack";
  import { errorMessage } from "$lib/utils/task-utils";
  import Icon from "../ui/Icon.svelte";

  let { editor }: { editor: TaskEditorState } = $props();
  const desktop = !isMockMode();
  let pathInput = $state<HTMLInputElement>();
  let commandInput = $state<HTMLInputElement>();
  let picking = $state(false);
  let dragging = $state(false);
  let dropSupported = $state(false);
  let pickerError = $state("");
  let preview = $derived(
    [editor.form.command, ...editor.form.args.split("\n")]
      .filter(Boolean)
      .map((part) => /\s/.test(part) ? '"' + part + '"' : part)
      .join(" ")
      .replaceAll("%%", "%"),
  );

  onMount(() => {
    if (editor.mode !== "new") return;
    if (pathInput && topModalContains(pathInput)) pathInput.focus();
    if (!desktop) return;
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void getCurrentWebview().onDragDropEvent(({ payload }) => {
      if (disposed || !editor.fileMode || !topModalContains(pathInput ?? null) || editor.saving || picking) {
        dragging = false;
        return;
      }
      dragging = payload.type === "enter" || payload.type === "over";
      if (payload.type === "drop") {
        if (payload.paths.length !== 1) pickerError = "一次请拖入一个文件。";
        else usePath(payload.paths[0]);
      }
    }).then((cleanup) => {
      if (disposed) cleanup();
      else {
        unlisten = cleanup;
        dropSupported = true;
      }
    }).catch(() => {
      // 无拖放时，仍可选择或粘贴文件路径。
    });
    return () => {
      disposed = true;
      unlisten?.();
    };
  });

  function usePath(path: string) {
    pickerError = "";
    editor.setFile(path);
  }

  async function browse() {
    if (picking) return;
    pickerError = "";
    picking = true;
    try {
      const selected = await pickScriptFile();
      if (selected) usePath(selected);
    } catch (failure) {
      pickerError = errorMessage(failure);
    } finally {
      picking = false;
    }
  }

  async function toggleSource() {
    editor.toggleSource();
    pickerError = "";
    await tick();
    (editor.fileMode ? pathInput : commandInput)?.focus();
  }
</script>

{#if editor.fileMode}
  <div class="source-label">
    <label for="script-path">脚本文件</label>
    <button type="button" class="btn-link" onclick={() => void toggleSource()} disabled={picking}>
      手动填写命令
    </button>
  </div>
  <div class="source-picker" class:dragging>
    <input
      id="script-path"
      bind:this={pathInput}
      type="text"
      value={editor.fileInput}
      oninput={(event) => usePath(event.currentTarget.value)}
      onpaste={(event) => {
        const text = event.clipboardData?.getData("text")?.trim();
        if (text && /[\r\n]/.test(text)) {
          event.preventDefault();
          pickerError = "一次请粘贴一个文件路径。";
        }
      }}
      placeholder={dragging ? "松开以识别文件" : dropSupported ? "拖入文件，或粘贴完整路径" : "粘贴脚本或程序的完整路径"}
      spellcheck="false"
      autocomplete="off"
      aria-invalid={!!editor.fileError}
    />
    {#if desktop}
      <button type="button" class="btn" onclick={() => void browse()} disabled={picking}>
        <Icon name="folder" size={17} /> 选择文件
      </button>
    {/if}
  </div>
  {#if pickerError || editor.fileError}
    <p class="source-note field-error" role="status">{pickerError || editor.fileError}</p>
  {:else if editor.file}
    <button
      type="button"
      class="command-preview"
      title={preview + "\n工作目录 " + editor.form.workingDir.replaceAll("%%", "%")}
      onclick={() => void toggleSource()}
    >
      <Icon name="terminal" size={17} />
      <code class="truncate">{preview}</code>
      <span>调整参数</span><Icon name="chevron-right" size={14} />
    </button>
  {:else}
    <p class="source-note field-hint">支持 Python、Node.js、PowerShell、批处理等。</p>
  {/if}
{:else}
  <div class="form-grid">
    <label class="field">
      <span>运行命令</span>
      <input id="script-command" type="text" bind:this={commandInput} bind:value={editor.form.command} spellcheck="false" placeholder="例如 python 或 node" />
    </label>
    <div>
      <div class="source-label">
        <label for="script-directory">工作目录</label>
        {#if editor.mode === "new"}
          <button type="button" class="btn-link" onclick={() => void toggleSource()}>从文件识别</button>
        {/if}
      </div>
      <input id="script-directory" type="text" bind:value={editor.form.workingDir} spellcheck="false" placeholder="例如 D:\Scripts" />
    </div>
    <label class="field wide">
      <span>参数（每行一个）</span>
      <textarea bind:value={editor.form.args} rows="3" spellcheck="false" placeholder="每行一个参数，路径不用加引号"></textarea>
    </label>
  </div>
{/if}

<style>
  .source-label, .source-picker, .command-preview {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .source-label {
    justify-content: space-between;
    color: var(--ink-muted);
    font-size: var(--fs-4);
    margin-bottom: 6px;
  }
  .source-label button { font-size: inherit; }
  .source-picker input { min-width: 0; flex: 1; }
  .source-picker.dragging input {
    outline: 2px dashed var(--primary);
    background: var(--primary-soft);
  }
  .command-preview, .source-note {
    width: 100%;
    padding: 5px 0;
    margin-top: var(--s-1);
    line-height: 20px;
  }
  .command-preview {
    background: transparent;
    border: none;
    font-size: var(--fs-4);
    color: var(--ink-muted);
    cursor: pointer;
  }
  .command-preview code {
    text-align: left;
    flex: 1;
    font-family: var(--mono);
  }
  .command-preview:hover, .command-preview span { color: var(--primary); }
  .form-grid { align-items: end; }
  @media (max-height: 640px) {
    .source-picker input { min-height: 34px; }
    .source-note, .command-preview { padding-bottom: 0; }
  }
</style>
