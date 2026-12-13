<script lang="ts">
  // 应用外壳：侧栏 + 页面切换 + 全局浮层（详情/编辑器/导入/配置/通知/退出）。
  // 这里不放业务逻辑，页面各自负责自己的内容。
  import { onMount, type Snippet } from "svelte";
  import "../app.css";
  import { isMockMode } from "$lib/backend";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { quitApp } from "$lib/api";
  import { BRAND } from "$lib/brand";
  import { app } from "$lib/state/app.svelte";
  import { hasModal } from "$lib/utils/modal-stack";
  import { errorMessage } from "$lib/utils/task-utils";
  import Sidebar, { mainNav } from "$lib/components/shell/Sidebar.svelte";
  import Sky from "$lib/components/shell/Sky.svelte";
  import AppTitlebar from "$lib/components/shell/AppTitlebar.svelte";
  import PageHeader from "$lib/components/shell/PageHeader.svelte";
  import ConsolePage from "$lib/components/overview/ConsolePage.svelte";
  import TaskPage from "$lib/components/tasks/TaskPage.svelte";
  import LogsPage from "$lib/components/logs/LogsPage.svelte";
  import SettingsPage from "$lib/components/settings/SettingsPage.svelte";
  import WorkflowPage from "$lib/components/workflow/WorkflowPage.svelte";
  import ConfigEditor from "$lib/components/settings/ConfigEditor.svelte";
  import TaskEditor from "$lib/components/tasks/TaskEditor.svelte";
  import PluginImport from "$lib/components/tasks/PluginImport.svelte";
  import Toast from "$lib/components/notifications/Toast.svelte";
  import ConfirmDialog from "$lib/components/ui/ConfirmDialog.svelte";

  let workflowLibrary = $state<Snippet>();
  let dragging = $state(false);
  let dropError = $state("");
  let confirmQuit = $state(false);
  let quitting = $state(false);
  let quitError = $state<string | null>(null);

  onMount(() => {
    app.initChrome();
    // 窄窗自动收起侧栏；放宽后恢复用户手动选择的状态。
    const narrow = window.matchMedia("(max-width: 900px)");
    const syncSidebar = () => app.syncSidebarForWidth(narrow.matches);
    syncSidebar();
    narrow.addEventListener("change", syncSidebar);
    let dispose: (() => void) | undefined;
    let cancelled = false;
    let unlistenDrop: (() => void) | undefined;
    if (!isMockMode()) {
      void getCurrentWebview().onDragDropEvent(({ payload }) => {
        if (payload.type === "leave") dragging = false;
        if (!app.snapshot || app.snapshot.configError || app.editor.open || hasModal() || app.notificationsOpen) {
          dragging = false;
          return;
        }
        if (payload.type === "enter") dragging = true;
        if (payload.type !== "drop") return;
        dragging = false;
        dropError = "";
        if (payload.paths.length !== 1) {
          dropError = "每次请拖入一个脚本文件。";
          return;
        }
        app.openNewTask(payload.paths[0]);
      }).then(stop => { if (cancelled) stop(); else unlistenDrop = stop; })
        .catch(() => { dropError = "拖放不可用，请在「新建脚本」中选择文件。"; });
    }
    void app.init().then((cleanup) => {
      if (cancelled) {
        cleanup();
      } else {
        dispose = cleanup;
      }
    });
    return () => {
      narrow.removeEventListener("change", syncSidebar);
      cancelled = true;
      dispose?.();
      unlistenDrop?.();
    };
  });

  /** 退出：confirm_exit=true 时先确认；false 时直接走。 */
  function requestQuit() {
    if (quitting) return;
    if (app.snapshot?.confirmExit === false) {
      void doQuit();
      return;
    }
    confirmQuit = true;
  }

  async function doQuit() {
    confirmQuit = false;
    quitting = true;
    quitError = null;
    try {
      await quitApp();
    } catch (failure) {
      quitError = errorMessage(failure);
      quitting = false;
    }
  }

  /** Ctrl+1..4 切换页面、Ctrl+B 收起/展开侧栏。 */
  function onWindowKeydown(event: KeyboardEvent) {
    if (!event.ctrlKey || event.altKey || event.metaKey || event.shiftKey) return;
    if (hasModal()) return;
    const target = event.target;
    if (target instanceof HTMLElement) {
      if (target.isContentEditable) return;
      const tag = target.tagName;
      if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
    }
    if (event.key.toLowerCase() === "n" && app.snapshot && !app.snapshot.configError) {
      event.preventDefault();
      app.openNewTask();
      return;
    }
    if (event.key.toLowerCase() === "b") {
      event.preventDefault();
      app.toggleSidebar();
      return;
    }
    const view = mainNav.find((item) => item.shortcut === event.key)?.view;
    if (!view) return;
    event.preventDefault();
    app.setView(view);
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<div class="window">
  <Sky />
  <AppTitlebar />

  <div class="app-shell" class:sidebar-collapsed={app.sidebarCollapsed}>
    <Sidebar onquit={requestQuit} {quitting} {workflowLibrary} />

    <main class="main">
      {#if app.snapshot === null}
        {#if app.loadError}
          <div class="page">
            <PageHeader title="连不上后端" icon="warning" lead={BRAND.name + " 没有读到配置或快照。"} />
            <div class="callout callout-danger">
              <div class="callout-title">读取失败</div>
              <p>{app.loadError}</p>
              <div class="callout-actions">
                <button type="button" class="btn btn-sm" onclick={() => void app.load()}>重试</button>
              </div>
            </div>
          </div>
        {:else}
          <div class="page">
            <PageHeader title="控制台" icon="console" lead="正在读取配置…" />
            <div class="skeleton-list" aria-label="正在加载">
              <div class="skeleton"></div>
              <div class="skeleton"></div>
              <div class="skeleton"></div>
            </div>
          </div>
        {/if}
      {:else if app.view === "console"}
        <ConsolePage />
      {:else if app.view === "task" && app.activeTask}
        {#key app.activeTask.id}
          <TaskPage task={app.activeTask} />
        {/key}
      {:else if app.view === "logs"}
        <LogsPage />
      {:else if app.view === "workflow"}
        <WorkflowPage bind:library={workflowLibrary} />
      {:else if app.view === "settings"}
        <SettingsPage />
      {:else}
        <ConsolePage />
      {/if}
    </main>
  </div>
</div>

{#if app.editor.open}
  {#key app.editor.session}
    <TaskEditor />
  {/key}
{/if}

{#if app.importOpen}
  <PluginImport />
{/if}

{#if app.configOpen}
  <ConfigEditor />
{/if}

{#if app.toastItems.length > 0 && !app.editor.open && !app.importOpen && !app.configOpen}
  <div class="toast-stack">
    {#each app.toastItems as item (item.key)}
      <Toast {item} />
    {/each}
  </div>
{/if}

{#if dragging}
  <div class="drop-target">松开以添加脚本</div>
{/if}
{#if dropError}
  <div class="dock-alert callout" role="alert">
    {dropError}
    <button type="button" class="banner-close" aria-label="关闭" onclick={() => (dropError = "")}>×</button>
  </div>
{/if}

{#if quitError}
  <div class="dock-alert callout callout-danger" role="alert">
    <div class="callout-title">退出请求失败</div>
    <p>{quitError}</p>
    <button type="button" class="banner-close" aria-label="关闭" onclick={() => (quitError = null)}>×</button>
  </div>
{/if}

{#if confirmQuit}
  <ConfirmDialog
    title={"退出 " + BRAND.name}
    message="所有正在运行的脚本都将停止。关闭窗口可让脚本继续在后台运行。"
    confirmLabel="停止全部并退出"
    tone="danger"
    busy={quitting}
    onconfirm={() => void doQuit()}
    oncancel={() => (confirmQuit = false)}
  />
{/if}
