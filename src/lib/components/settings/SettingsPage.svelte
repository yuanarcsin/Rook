<script lang="ts">
  import { onMount } from "svelte";
  import { BRAND } from "$lib/brand";
  import { app } from "$lib/state/app.svelte";
  import { reloadFromDisk } from "$lib/services/config";
  import {
    exportDiagnosticsPackage,
    loadAutostartStatus,
    loadToastStatus,
    openDirectory,
    sendTestToast,
    type Loaded,
  } from "$lib/services/system";
  import type { AutostartStatus, DiagnosticsResult, ToastStatus } from "$lib/api";
  import { formatTimestamp } from "$lib/utils/format";
  import {
    autostartLabel,
    autostartModeLabel,
    copyText,
    errorMessage,
  } from "$lib/utils/task-utils";
  import GlobalBanners from "../shell/GlobalBanners.svelte";
  import PageHeader from "../shell/PageHeader.svelte";
  import Icon from "../ui/Icon.svelte";
  import NightModeSettings from "./NightModeSettings.svelte";
  import SettingsRow from "./SettingsRow.svelte";
  import SettingsSection from "./SettingsSection.svelte";

  type Directory = "logs" | "data" | "config_dir";
  type CopyTarget = Directory | "diagnostics";

  let autostart = $state<Loaded<AutostartStatus>>({ status: null, error: null });
  let autostartLoading = $state(false);
  let toast = $state<Loaded<ToastStatus>>({ status: null, error: null });
  let toastBusy = $state(false);
  let toastNotice = $state<string | null>(null);
  let copied = $state<{ target: CopyTarget; message: string; ok: boolean } | null>(null);
  let openError = $state<{ target: Directory; message: string } | null>(null);
  let reloadError = $state<string | null>(null);
  let diagnostics = $state<DiagnosticsResult | null>(null);
  let diagnosticsError = $state<string | null>(null);
  let diagnosticsBusy = $state(false);

  const watchLabel: Record<string, string> = {
    watching: "监听中",
    polling: "回退轮询",
    disabled: "已关闭",
    error: "监听异常",
  };

  const themeOptions = [
    { value: "light", label: "浅色" },
    { value: "dark", label: "深色" },
    { value: "system", label: "跟随系统" },
  ] as const;

  let watch = $derived(app.snapshot?.configWatch ?? null);
  let toastLoading = $derived(!toast.status && !toast.error);

  onMount(() => {
    void refreshAutostart();
    void refreshToast();
  });

  async function refreshAutostart() {
    if (autostartLoading) return;
    autostartLoading = true;
    autostart = await loadAutostartStatus();
    autostartLoading = false;
  }

  async function refreshToast() {
    toast = await loadToastStatus();
  }

  async function testNotify() {
    if (toastBusy || toastLoading) return;
    toastBusy = true;
    toastNotice = null;
    const result = await sendTestToast();
    toast = result;
    if (result.status?.available) {
      toastNotice = "已发送一条测试通知。";
    }
    toastBusy = false;
  }

  async function copy(target: CopyTarget, path: string) {
    if (!path) return;
    const ok = await copyText(path);
    copied = { target, message: ok ? "已复制路径。" : "复制失败，请手动选择路径。", ok };
  }

  async function open(kind: Directory) {
    openError = null;
    try {
      await openDirectory(kind);
    } catch (failure) {
      openError = { target: kind, message: errorMessage(failure) };
    }
  }

  async function reload() {
    if (app.busy) return;
    reloadError = null;
    try {
      await reloadFromDisk();
    } catch (failure) {
      reloadError = errorMessage(failure);
    }
  }

  async function exportDiagnostics() {
    if (diagnosticsBusy) return;
    diagnosticsBusy = true;
    diagnosticsError = null;
    try {
      diagnostics = await exportDiagnosticsPackage();
    } catch (failure) {
      diagnostics = null;
      diagnosticsError = errorMessage(failure);
    } finally {
      diagnosticsBusy = false;
    }
  }

  function openEvents() {
    app.logRunId = null;
    app.logSegment = "event";
    app.setView("logs");
  }
</script>

<div class="page">
  <div class="settings-content">
    <PageHeader title="设置" />
    <GlobalBanners />

    <SettingsSection id="settings-theme-title" title="外观">
      <div class="theme-options" role="radiogroup" aria-labelledby="settings-theme-title">
        {#each themeOptions as option (option.value)}
          <label>
            <input
              type="radio"
              name="settings-theme"
              value={option.value}
              checked={app.themePref === option.value}
              onchange={() => app.setThemePref(option.value)}
            />
            <span class="preview" aria-hidden="true">
              {#each (option.value === "system" ? ["light", "dark"] : [option.value]) as palette}
                <span class="sample" class:dark={palette === "dark"}>
                  <span class="mini-app">
                    <span class="mini-rail"></span>
                    <span class="mini-content"><i></i><i></i><i></i></span>
                  </span>
                </span>
              {/each}
            </span>
            <span>{option.label}</span>
          </label>
        {/each}
      </div>
    </SettingsSection>

    {#if app.snapshot && !app.snapshot.configError}
      <NightModeSettings night={app.snapshot.night} revision={app.snapshot.configRevision} />
    {/if}

    <SettingsSection id="settings-general" title="系统">
      <SettingsRow icon="power" title="开机自启">
        {#snippet description()}
          {#if autostartLoading}
            正在读取启动设置…
          {:else if autostart.error}
            <p class="tone-bad" role="alert">{autostart.error}</p>
          {:else if autostart.status}
            {#if autostart.status.error}
              <p class="tone-bad" role="alert">{autostart.status.error}</p>
            {:else}
              <p title={autostartModeLabel[autostart.status.mode] ?? autostart.status.mode}>{autostartLabel(autostart.status)}</p>
            {/if}
            {#if autostart.status.expectedValue && !autostart.status.matches}
              <code class="path-text">{autostart.status.expectedValue}</code>
            {/if}
          {/if}
        {/snippet}
        {#snippet actions()}
          <button type="button" class="btn btn-secondary" onclick={() => void refreshAutostart()} aria-disabled={autostartLoading}>
            {autostartLoading ? "读取中…" : "刷新"}
          </button>
        {/snippet}
      </SettingsRow>

      <SettingsRow icon="bell" title="系统通知">
        {#snippet description()}
          {#if toast.error}
            <p class="tone-bad" role="alert">{toast.error}</p>
          {:else if toast.status}
            {toast.status.available ? "Windows 通知可用" : toast.status.reason ?? "Windows 通知不可用"}
          {:else}
            正在读取通知状态…
          {/if}
          {#if toastNotice}<p class="tone-ok" role="status">{toastNotice}</p>{/if}
        {/snippet}
        {#snippet actions()}
          <button type="button" class="btn btn-secondary" onclick={() => void testNotify()} aria-disabled={toastBusy || toastLoading}>
            {toastBusy ? "发送中…" : "测试通知"}
          </button>
        {/snippet}
      </SettingsRow>

    </SettingsSection>

    {#snippet pathFeedback(target: CopyTarget)}
      {#if copied?.target === target}
        <p class={copied.ok ? "tone-ok" : "tone-bad"} role={copied.ok ? "status" : "alert"}>{copied.message}</p>
      {/if}
      {#if openError?.target === target}
        <p class="tone-bad" role="alert">{openError.message}</p>
      {/if}
    {/snippet}

    {#snippet copyButton(target: CopyTarget, path: string, label: string)}
      <button
        type="button"
        class="btn btn-ghost utility-button"
        aria-label={label}
        title={label}
        disabled={!path}
        onclick={() => void copy(target, path)}
      >
        <Icon name="copy" size={17} />
      </button>
    {/snippet}

    <SettingsSection id="settings-files" title="配置与文件">
      <SettingsRow icon="refresh" title="配置自动重载">
        {#snippet description()}
          {#if watch}
            <p>{watchLabel[watch.state] ?? watch.state}{watch.lastReloadAt ? " · 上次重载 " + formatTimestamp(watch.lastReloadAt) : ""}</p>
            {#if watch.lastError}
              <p class="tone-bad">{watch.lastError.file}:{watch.lastError.line} {watch.lastError.message}</p>
            {/if}
          {:else}
            正在读取重载状态…
          {/if}
          {#if reloadError}<p class="tone-bad" role="alert">{reloadError}</p>{/if}
        {/snippet}
        {#snippet actions()}
          <button type="button" class="btn btn-secondary" onclick={() => void reload()} aria-disabled={app.busy}>
            {app.busy ? "重载中…" : "重新加载"}
          </button>
        {/snippet}
      </SettingsRow>
      <SettingsRow icon="file" title="配置文件">
        {#snippet description()}
          <code class="path-text">{app.snapshot?.configPath ?? "—"}</code>
          {@render pathFeedback("config_dir")}
        {/snippet}
        {#snippet actions()}
          <button
            type="button"
            class="btn btn-ghost utility-button"
            aria-label="打开配置目录"
            title="打开配置目录"
            onclick={() => void open("config_dir")}
          >
            <Icon name="folder" size={17} />
          </button>
          {@render copyButton("config_dir", app.snapshot?.configPath ?? "", "复制配置文件路径")}
          <button type="button" class="btn btn-secondary" onclick={() => app.openConfig()}>
            编辑配置
          </button>
        {/snippet}
      </SettingsRow>

      <SettingsRow icon="folder" title="数据目录">
        {#snippet description()}
          <code class="path-text">{app.snapshot?.dataDir ?? "—"}</code>
          {@render pathFeedback("data")}
        {/snippet}
        {#snippet actions()}
          {@render copyButton("data", app.snapshot?.dataDir ?? "", "复制数据目录路径")}
          <button type="button" class="btn btn-secondary" aria-label="打开数据目录" onclick={() => void open("data")}>
            打开目录
          </button>
        {/snippet}
      </SettingsRow>

      <SettingsRow icon="logs" title="脚本日志">
        {#snippet description()}
          <p>按脚本分别存放</p>
          {@render pathFeedback("logs")}
        {/snippet}
        {#snippet actions()}
          <button type="button" class="btn btn-secondary" aria-label="打开日志目录" onclick={() => void open("logs")}>
            打开目录
          </button>
        {/snippet}
      </SettingsRow>
    </SettingsSection>

    <SettingsSection id="settings-maintenance" title="维护">
      <SettingsRow icon="plug" title="诊断包">
        {#snippet description()}
          <p>包含版本、配置与日志，分享前请检查敏感信息。</p>
          {#if diagnostics}
            <p role="status">已导出 {diagnostics.files} 个文件到 <code class="path-text">{diagnostics.path}</code></p>
            {@render pathFeedback("diagnostics")}
          {/if}
          {#if diagnosticsError}<p class="tone-bad" role="alert">{diagnosticsError}</p>{/if}
        {/snippet}
        {#snippet actions()}
          {#if diagnostics}
            {@render copyButton("diagnostics", diagnostics.path, "复制诊断包路径")}
          {/if}
          <button type="button" class="btn btn-secondary" onclick={() => void exportDiagnostics()} aria-disabled={diagnosticsBusy}>
            {diagnosticsBusy ? "导出中…" : "导出诊断包"}
          </button>
        {/snippet}
      </SettingsRow>

      <SettingsRow icon="activity" title="应用事件">
        {#snippet description()}
          <p>最近 200 条事件</p>
        {/snippet}
        {#snippet actions()}
          <button type="button" class="btn btn-secondary" onclick={openEvents}>
            查看事件
          </button>
        {/snippet}
      </SettingsRow>
    </SettingsSection>

    <footer class="settings-footer">{BRAND.name} {app.snapshot?.appVersion ?? "—"}</footer>
  </div>
</div>

<style>
  .settings-content {
    max-inline-size: 56rem;
    margin-inline: auto;
  }

  .settings-content :global(.page-head) {
    margin-block-end: var(--s-5);
  }

  .settings-content .utility-button {
    flex: none;
    inline-size: 34px;
    block-size: 34px;
    padding: 0;
  }

  .settings-content .path-text {
    font: inherit;
  }

  .theme-options {
    container-type: inline-size;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: clamp(12px, 2vw, 24px);
    padding-block: 5px 0;
  }

  .theme-options label {
    position: relative;
    cursor: pointer;
    display: grid;
    text-align: center;
    gap: 10px;
    color: var(--ink-muted);
    font-size: var(--fs-4);
  }

  .theme-options label:hover { color: var(--primary); }
  .theme-options label:has(:checked) { color: var(--primary); font-weight: 600; }
  .theme-options input { position: absolute; opacity: 0; width: 1px; height: 1px; }

  .preview {
    display: grid;
    block-size: clamp(78px, 12cqi, 110px);
    position: relative;
    border-radius: var(--r-md);
    transition: box-shadow var(--dur-base);
  }

  .theme-options input:checked + .preview {
    box-shadow: 0 0 0 3px var(--surface), 0 0 0 5px var(--primary);
  }

  .theme-options input:focus-visible + .preview {
    outline: 2px solid var(--ink);
    outline-offset: 7px;
  }

  .sample {
    position: absolute;
    inset: 0;
    overflow: hidden;
    border-radius: inherit;
    --window: #edf3ff;
    --paper: #ffffff;
    --line: #dbe4f6;
    --title: #7288be;
    --accent: #687df1;
    background: linear-gradient(130deg, #cce8ff, #d5dcff 60%, #e6dbff);
  }

  .sample.dark {
    --window: #212942;
    --paper: #2e3752;
    --line: #485473;
    --title: #a3b2d3;
    --accent: #a3b6ff;
    background: linear-gradient(130deg, #151e38, #344578 62%, #5b599d);
  }

  .sample + .sample { clip-path: inset(0 0 0 50%); }

  .mini-app {
    position: absolute;
    inset: 17% 13% -14%;
    display: grid;
    grid-template-columns: 27% 1fr;
    background: var(--window);
    box-shadow: 0 4px 16px #1d28602b;
    border-radius: 9px;
    padding: 7% 3% 4% 3%;
    transition: translate var(--dur-base) var(--ease);
  }

  @media (prefers-reduced-motion: no-preference) {
    .theme-options label:hover .mini-app { translate: 0 -3px; }
  }

  .mini-rail::before, .mini-content::before, .mini-content::after, .mini-content i {
    content: "";
    display: block;
    border-radius: 5px;
    background: var(--line);
    height: 4px;
  }

  .mini-rail::before {
    width: 75%;
    margin-top: 6px;
    background: var(--accent);
    box-shadow: 0 11px var(--line), 0 22px var(--line);
  }

  .mini-content {
    position: relative;
    padding: 10% 12%;
    background: var(--paper);
    border-radius: 6px;
  }

  .mini-content::before { width: 36%; background: var(--title); margin-bottom: 12px; }
  .mini-content::after {
    position: absolute;
    top: 8px;
    right: 10%;
    background: var(--accent);
    width: 17%;
    height: 7px;
  }

  .mini-content i { margin-top: 7px; }
  .mini-content i:nth-child(2) { width: 72%; }

  @media (forced-colors: active) {
    .theme-options input:checked + .preview { outline: 2px solid Highlight; }
  }

  .settings-footer {
    padding-block-start: var(--s-4);
    color: var(--ink-muted);
    font-size: var(--fs-4);
    font-variant-numeric: tabular-nums;
  }
</style>
