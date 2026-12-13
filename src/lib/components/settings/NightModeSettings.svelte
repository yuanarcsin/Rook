<script lang="ts">
  import { saveNightSettings, type NightView } from "$lib/api";
  import { reloadFromDisk } from "$lib/services/config";
  import { app } from "$lib/state/app.svelte";
  import { formatWhen } from "$lib/utils/format";
  import { validateNightWindow } from "$lib/utils/schedule";
  import { errorMessage } from "$lib/utils/task-utils";
  import SettingsRow from "./SettingsRow.svelte";
  import SettingsSection from "./SettingsSection.svelte";

  let { night, revision }: { night: NightView; revision: string } = $props();

  type TimeDraft = { start: string; end: string; revision: string };
  const draftKey = "rook-night-time-draft";
  let draft = $state<TimeDraft | null>(readDraft());
  let saving = $state<"mode" | "window" | null>(null);
  let conflict = $state(false);
  let error = $state<string | null>(null);
  let notice = $state<string | null>(null);
  let showValidation = $state(false);
  let startInput: HTMLInputElement;
  let endInput: HTMLInputElement;

  let start = $derived(draft?.start ?? night.start);
  let end = $derived(draft?.end ?? night.end);
  let dirty = $derived(start !== night.start || end !== night.end);
  let busy = $derived(saving !== null || app.busy);
  let locked = $derived(busy || conflict || !revision);
  let validation = $derived(showValidation ? validateNightWindow(start, end) : null);

  function readDraft(): TimeDraft | null {
    try {
      const data: Partial<TimeDraft> | null = JSON.parse(sessionStorage.getItem(draftKey) ?? "null");
      if (data && typeof data.start === "string" && typeof data.end === "string" && typeof data.revision === "string") {
        return { start: data.start, end: data.end, revision: data.revision };
      }
    } catch {
      return null;
    }
    return null;
  }

  function keepDraft(next: TimeDraft | null) {
    draft = next;
    try {
      if (next) sessionStorage.setItem(draftKey, JSON.stringify(next));
      else sessionStorage.removeItem(draftKey);
    } catch {
      // Storage may be unavailable in some WebViews.
    }
  }

  function updateTime(field: "start" | "end", value: string) {
    const next = { start, end, revision: draft?.revision ?? revision, [field]: value };
    keepDraft(next.start === night.start && next.end === night.end ? null : next);
    if (!conflict) error = null;
    notice = null;
  }

  async function save(action: "mode" | "window") {
    if (locked) return;
    const editingWindow = action === "window";
    if (editingWindow && !dirty) return;
    if (editingWindow && validateNightWindow(start, end)) {
      showValidation = true;
      (start ? endInput : startInput)?.focus();
      return;
    }
    const expectedRevision = editingWindow ? draft?.revision ?? revision : revision;
    const settings = editingWindow
      ? { enabled: night.enabled, start, end }
      : { enabled: !night.enabled, start: night.start, end: night.end };
    if (editingWindow) showValidation = false;
    notice = null;
    error = null;
    saving = action;
    try {
      const result = await saveNightSettings(settings, expectedRevision);
      app.applySnapshot(result.snapshot);
      if (editingWindow) {
        keepDraft(null);
        notice = result.changed ? "已保存夜间时段。" : null;
      } else if (draft?.revision === expectedRevision) {
        keepDraft({ ...draft, revision: result.revision });
      }
    } catch (failure) {
      conflict = (failure as { stage?: string } | null)?.stage === "conflict";
      error = errorMessage(failure);
    } finally {
      saving = null;
    }
  }

  async function reload() {
    try {
      await reloadFromDisk();
      if (draft && app.snapshot) keepDraft({ ...draft, revision: app.snapshot.configRevision });
      conflict = false;
      error = null;
    } catch (failure) {
      error = errorMessage(failure);
    }
  }
</script>

<SettingsSection id="settings-monitoring" title="运行时段">
  <SettingsRow icon="moon" title="夜间轻量模式">
    {#snippet description()}
      {#if night.enabled}
        {#if night.nextSwitchAt !== null}
          {formatWhen(night.nextSwitchAt)} {night.mode === "night" ? "恢复日间运行" : "进入夜间模式"}
        {:else}
          {night.mode === "night" ? "夜间运行中" : "日间运行中"}
        {/if}
      {:else}
        在指定时段应用各脚本的夜间策略
      {/if}
    {/snippet}
    {#snippet actions()}
      {#if saving === "mode"}<span class="switch-caption">正在保存…</span>{/if}
      <button
        class="night-switch"
        type="button"
        role="switch"
        aria-label="夜间轻量模式"
        aria-checked={night.enabled}
        onclick={() => void save("mode")}
        aria-disabled={locked}
      ></button>
    {/snippet}
  </SettingsRow>

  <SettingsRow icon="clock" title="夜间时段">
    {#snippet description()}
      {#if start && end && start > end}跨至次日{/if}
    {/snippet}
    {#snippet actions()}
      <form class="night-form" novalidate onsubmit={(event) => {
        event.preventDefault();
        if (conflict && !busy) void reload();
        else void save("window");
      }}>
        <div class="time-controls">
          <label>
            <input aria-label="开始时间" type="time" value={start} required readonly={locked}
              aria-describedby="night-window-feedback" aria-invalid={!!validation && (!start || start === end)}
              bind:this={startInput}
              onblur={() => { showValidation = dirty; }}
              oninput={(event) => updateTime("start", event.currentTarget.value)} />
          </label>
          <span aria-hidden="true">至</span>
          <label>
            <input aria-label="结束时间" type="time" value={end} required readonly={locked}
              aria-describedby="night-window-feedback" aria-invalid={!!validation && (!end || start === end)}
              bind:this={endInput}
              onblur={() => { showValidation = dirty; }}
              oninput={(event) => updateTime("end", event.currentTarget.value)} />
          </label>
          {#if dirty || conflict}
            <button
              type="submit"
              class="btn"
              class:btn-primary={dirty && !conflict}
              class:btn-secondary={!dirty || conflict}
              aria-disabled={conflict ? busy : locked || !dirty}
              aria-describedby="night-window-feedback"
            >
              {conflict ? "重新读取配置" : saving === "window" ? "正在保存…" : "保存时段"}
            </button>
          {/if}
        </div>
        <div id="night-window-feedback" class="time-feedback">
          {#if error || validation}
            <p class="tone-bad" role="alert">{error ?? validation}</p>
          {:else if notice}
            <p class="tone-ok" role="status">{notice}</p>
          {/if}
        </div>
      </form>
    {/snippet}
  </SettingsRow>
</SettingsSection>

<style>
  .switch-caption {
    color: var(--ink-muted);
    font-size: var(--fs-4);
  }

  .night-switch {
    position: relative;
    display: grid;
    align-items: center;
    inline-size: 36px;
    block-size: 36px;
    padding: 0;
    border: 0;
    border-radius: var(--r-full);
    background: transparent;
    cursor: pointer;
  }

  .night-switch::before,
  .night-switch::after {
    content: "";
    position: absolute;
    border-radius: var(--r-full);
  }

  .night-switch::before {
    inline-size: 100%;
    block-size: 21px;
    background: color-mix(in srgb, var(--ink-faint) 42%, var(--surface-2));
    transition: background-color var(--dur-fast) var(--ease);
  }

  .night-switch::after {
    inset-inline-start: 2px;
    inline-size: 17px;
    block-size: 17px;
    background: var(--surface);
    box-shadow: 0 1px 3px #18356630;
    transition: transform var(--dur-fast) var(--ease), background-color var(--dur-fast) var(--ease);
  }

  .night-switch[aria-checked="true"]::before {
    background: var(--primary);
  }

  .night-switch[aria-checked="true"]::after {
    transform: translateX(15px);
  }

  .night-switch[aria-disabled="true"] {
    opacity: 0.6;
    cursor: not-allowed;
  }

  @media (forced-colors: active) {
    .night-switch::after {
      border: 1px solid ButtonText;
    }
  }

  .night-form {
    display: grid;
    gap: var(--s-1);
    min-inline-size: 0;
  }

  .time-controls {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    color: var(--ink-faint);
    font-size: var(--fs-4);
    gap: var(--s-2);
  }

  .night-form label {
    display: grid;
    gap: var(--s-1);
    color: var(--ink-muted);
    font-size: var(--fs-4);
    line-height: 1.2;
  }

  .night-form input {
    min-block-size: 36px;
    inline-size: 7rem;
    padding: 0 var(--s-2);
    border: 1px solid transparent;
    border-radius: var(--r-sm);
    background: var(--surface-2);
    color: var(--ink);
    font-family: inherit;
    font-size: var(--fs-3);
    font-variant-numeric: tabular-nums;
  }

  .night-form input[aria-invalid="true"] {
    border-color: var(--danger);
  }

  .time-feedback:empty { display: none; }

  .time-feedback {
    color: var(--ink-muted);
    font-size: var(--fs-4);
    line-height: 1.55;
  }

  @media (max-width: 639px), (pointer: coarse) {
    .night-form input {
      min-block-size: 44px;
    }
  }
</style>
