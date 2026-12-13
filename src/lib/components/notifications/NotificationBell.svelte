<script lang="ts">
  // 通知中心：侧栏底部的「通知」行 + 向右展开的面板。列表说“谁、出了什么事”，技术细节逐条展开。
  import { tick } from "svelte";
  import { app, type NotificationItem } from "$lib/state/app.svelte";
  import { formatTimestamp } from "$lib/utils/format";
  import {
    formatRelativeTime,
    humanizeNotification,
    notificationKindLabel,
  } from "$lib/utils/notification-text";
  import Icon from "../ui/Icon.svelte";
  import NotificationIcon from "./NotificationIcon.svelte";

  let root = $state<HTMLDivElement | null>(null);
  let panel = $state<HTMLDivElement | null>(null);
  let bell = $state<HTMLButtonElement | null>(null);
  let expanded = $state.raw<NotificationItem | null>(null);
  let onlyUnread = $state(false);

  let unread = $derived(app.unreadCount);
  let total = $derived(app.notifications.length);
  // 新提醒到来会淘汰最老的记录。仅在当前视图暂留正在阅读的事件，
  // 不占用历史条数；配置提醒由快照控制，问题解决后应立即消失。
  let items = $derived.by(() => {
    const current = expanded;
    const visible = onlyUnread
      ? app.notifications.filter(item => !item.read || item.key === current?.key)
      : app.notifications;
    if (current && current.key > 0 && total && !visible.some(item => item.key === current.key)) {
      return [...visible, current];
    }
    return visible;
  });

  $effect(() => {
    if (app.notificationsOpen) {
      void tick().then(() => panel?.focus({ preventScroll: true }));
    } else {
      onlyUnread = false;
      expanded = null;
    }
  });

  function close() {
    app.closeNotifications();
    bell?.focus();
  }

  function onWindowClick(event: MouseEvent) {
    if (!app.notificationsOpen) return;
    if (root && event.composedPath().includes(root)) return;
    app.closeNotifications();
  }

  function onWindowKeydown(event: KeyboardEvent) {
    // 面板有焦点时才处理 Esc：上层可能还开着编辑器或导入对话框。
    if (!app.notificationsOpen || event.key !== "Escape") return;
    const active = document.activeElement;
    if (active instanceof Node && root?.contains(active)) {
      event.preventDefault();
      close();
    }
  }

  async function toggleItem(key: number, row: HTMLButtonElement) {
    app.markRead(key);
    expanded = expanded?.key === key ? null : app.notifications.find(item => item.key === key) ?? null;
    if (expanded === null) {
      if (onlyUnread || !items.some(item => item.key === key)) panel?.focus({ preventScroll: true });
      return;
    }
    await tick();
    // 在列表底部展开时也让详情起点可见，超长记录仍从标题开始读。
    const item = row.closest(".notif-item");
    const list = item?.parentElement;
    if (item && list) {
      item.scrollIntoView({ block: item.clientHeight > list.clientHeight ? "start" : "nearest" });
    }
  }

  function updateList(action: "read" | "clear" | number) {
    if (typeof action === "number") app.dismissNotification(action);
    else if (action === "read") app.markAllRead();
    else app.clearNotifications();
    expanded = null;
    if (!total) onlyUnread = false;
    panel?.focus({ preventScroll: true });
  }
</script>

<svelte:window onclick={onWindowClick} onkeydown={onWindowKeydown} />

<div class="notif-anchor notif-side" bind:this={root}>
  <button
    type="button"
    class="nav-item notif-side-item"
    bind:this={bell}
    aria-label={unread > 0 ? "通知，" + unread + " 条未读" : "通知"}
    aria-haspopup="dialog"
    aria-controls={app.notificationsOpen ? "notifications-panel" : undefined}
    aria-expanded={app.notificationsOpen}
    title="通知"
    onclick={() => app.toggleNotifications()}
  >
    <span class="nav-icon"><Icon name="bell" size={18} /></span>
    <span class="notif-side-label">通知</span>
    {#if unread > 0}
      <span class="notif-side-count">{unread > 9 ? "9+" : unread}</span>
    {/if}
  </button>

  {#if app.notificationsOpen}
    <div class="notif-card" id="notifications-panel" role="dialog" aria-label="通知" tabindex="-1" bind:this={panel}>
      <header class="notif-head">
        {#if total > 0}
          <div class="segmented" role="group" aria-label="通知筛选">
            <button type="button" aria-pressed={!onlyUnread} onclick={() => (onlyUnread = false)}>
              全部
            </button>
            <button type="button" aria-pressed={onlyUnread} onclick={() => (onlyUnread = true)}>
              未读{unread ? " " + unread : ""}
            </button>
          </div>
        {:else}
          <h2>通知</h2>
        {/if}
        <div class="notif-head-actions">
          {#if unread}
            <button type="button" class="btn-link" onclick={() => updateList("read")}>全部已读</button>
          {/if}
          {#if total}
            <button type="button" class="icon-btn clear" aria-label="清空" title="清空通知" onclick={() => updateList("clear")}>
              <Icon name="trash" size={16} />
            </button>
          {/if}
          <button type="button" class="icon-btn" aria-label="关闭通知" title="关闭通知" onclick={close}>
            <Icon name="close" size={18} />
          </button>
        </div>
      </header>

      <div class="notif-list">
        {#if items.length === 0}
          <div class="notif-empty" role="status">
            <Icon name="bell" size={30} stroke={1.2} />
            {total === 0 ? "暂无通知" : "没有未读通知"}
          </div>
        {:else}
          {#each items as item (item.key)}
            {@const human = humanizeNotification(item)}
            {@const open = expanded?.key === item.key}
            <div class="notif-item" class:unread={!item.read}>
              <button
                type="button"
                class="notif-row"
                aria-expanded={open}
                onclick={(event) => void toggleItem(item.key, event.currentTarget)}
              >
                <NotificationIcon tone={human.tone} kind={item.kind} />
                <span class="notif-body">
                  <span class="notif-title">{human.title}</span>
                  <span class="notif-summary">{human.summary}</span>
                  <span class="notif-meta">
                    {formatRelativeTime(item.at)}
                    {#if item.count > 1}
                      · 涉及 {item.count} 个脚本
                    {:else if item.taskName && !human.title.includes(item.taskName)}
                      · {item.taskName}
                    {/if}
                  </span>
                </span>
              </button>

              {#if open}
                {@const taskId = item.taskId}
                <div class="notif-detail">
                  <dl>
                    <dt>时间</dt>
                    <dd>{formatTimestamp(item.at)}</dd>
                    {#if item.taskName}
                      <dt>脚本</dt>
                      <dd>
                        {item.taskName}
                        {#if taskId}<code>{taskId}</code>{/if}
                      </dd>
                    {/if}
                    <dt>类型</dt>
                    <dd>
                      {notificationKindLabel[item.kind]}
                      <code>{item.kind}</code>
                    </dd>
                    <dt>原始信息</dt>
                    <dd class="notif-raw">{item.message}</dd>
                  </dl>
                  <div class="notif-actions">
                    {#if taskId}
                      <button
                        type="button"
                        class="btn btn-ghost btn-sm"
                        onclick={() => {
                          app.openLogsFor(taskId);
                          app.closeNotifications();
                        }}
                      >
                        查看日志
                      </button>
                    {/if}
                    {#if item.kind === "config_error"}
                      <button
                        type="button"
                        class="btn btn-ghost btn-sm"
                        onclick={() => {
                          app.openConfig();
                          app.closeNotifications();
                        }}
                      >
                        打开配置
                      </button>
                    {/if}
                    <button
                      type="button"
                      class="btn btn-ghost btn-sm"
                      onclick={() => updateList(item.key)}
                    >
                      删除这条
                    </button>
                  </div>
                </div>
              {/if}
            </div>
          {/each}
        {/if}
      </div>
    </div>
  {/if}
</div>
