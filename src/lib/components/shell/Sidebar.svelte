<script module lang="ts">
  export const mainNav = [
    { view: "console", label: "控制台", icon: "console", shortcut: "1" },
    { view: "workflow", label: "脚本编排", icon: "workflow", shortcut: "4" },
    { view: "logs", label: "日志", icon: "logs", shortcut: "2" },
    { view: "settings", label: "设置", icon: "settings", shortcut: "3" },
  ] as const;
</script>

<script lang="ts">
  // 侧栏：产品名、主导航、脚本列表与全局状态。
  import type { Snippet } from "svelte";
  import { isMockMode } from "$lib/backend";
  import { app } from "$lib/state/app.svelte";
  import { displayStatus, displayStatusLabel, statusTone } from "$lib/utils/task-utils";
  import NotificationBell from "../notifications/NotificationBell.svelte";
  import Icon from "../ui/Icon.svelte";

  let { onquit, quitting = false, workflowLibrary }: {
    onquit: () => void; quitting?: boolean; workflowLibrary?: Snippet;
  } = $props();

  let mock = isMockMode();
  function taskLabel(taskId: string): string {
    const task = app.tasks.find((entry) => entry.id === taskId);
    if (!task) return "";
    return (task.name || task.id) + " · " + (displayStatusLabel[displayStatus(task)] ?? displayStatus(task));
  }
</script>

<aside class="sidebar" id="app-sidebar">
  <nav class="nav" aria-label="主导航">
    {#each mainNav as item (item.view)}
      <button
        type="button"
        class="nav-item"
        aria-current={app.view === item.view ? "page" : undefined}
        aria-label={item.label}
        title={item.label + "（Ctrl+" + item.shortcut + "）"}
        aria-keyshortcuts={"Control+" + item.shortcut}
        onclick={() => app.setView(item.view)}
      >
        <span class="nav-icon"><Icon name={item.icon} size={18} /></span>
        <span class="nav-label">{item.label}</span>
      </button>
    {/each}
  </nav>

  {#if app.view === "workflow"}
    {#if !app.sidebarCollapsed && workflowLibrary}
      <div class="sidebar-section">
        {@render workflowLibrary()}
      </div>
    {/if}
  {:else if app.tasks.length}
    <div class="sidebar-section">
      <div class="sidebar-section-head">
        <span class="sidebar-section-title">脚本</span>
        <button
          type="button"
          class="icon-btn tiny"
          aria-label="新建脚本"
          title="新建脚本 (Ctrl+N)"
          onclick={() => app.openNewTask()}
          disabled={app.snapshot === null || app.editor.open || !!app.snapshot.configError}
        >
          <Icon name="plus" size={15} />
        </button>
      </div>
      {#if !app.sidebarCollapsed}
        <div class="script-list">
          {#each app.tasks as task (task.id)}
            <button
              type="button"
              class="script-item"
              aria-current={app.view === "task" && app.activeTaskId === task.id ? "page" : undefined}
              aria-label={taskLabel(task.id)}
              title={taskLabel(task.id)}
              onclick={() => app.openTask(task.id)}
            >
              <span class={"nav-icon beacon tone-" + statusTone(displayStatus(task))}><i></i></span>
              <span class="nav-label truncate">{task.name || task.id}</span>
            </button>
          {/each}
        </div>
      {/if}
    </div>
  {/if}

  {#if mock}
    <span class="demo-tag" title="演示数据不会读写磁盘或启动脚本">演示数据</span>
  {/if}
  <div class="sidebar-foot">
    <NotificationBell />
    <button
      type="button"
      class="quit-btn"
      title="停止全部脚本并退出"
      aria-label="停止全部脚本并退出"
      onclick={onquit}
      disabled={quitting}
    >
      <span class="quit-icon"><Icon name="power" size={16} /></span>
      <span class="quit-label">{quitting ? "正在退出…" : "退出"}</span>
    </button>
  </div>
</aside>
