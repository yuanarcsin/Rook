<script lang="ts">
  import type { Snippet } from "svelte";
  import Icon, { type IconName } from "../ui/Icon.svelte";

  let {
    title,
    lead = null,
    actions = null,
    icon = null,
  }: { title: string; lead?: string | null; actions?: Snippet | null; icon?: IconName | null } = $props();
</script>

<header class="page-head">
  <div class="page-head-text">
    {#if icon}<span class="page-icon"><Icon name={icon} size={22} /></span>{/if}
    <div class="page-heading">
      <h1 class="page-title">{title}</h1>
      {#if lead}<p class="page-lead">{lead}</p>{/if}
    </div>
  </div>
  {#if actions}<div class="head-actions">{@render actions()}</div>{/if}
</header>
