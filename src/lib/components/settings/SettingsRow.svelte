<script lang="ts">
  import type { Snippet } from "svelte";

  import Icon, { type IconName } from "../ui/Icon.svelte";

  let { title, icon, description, actions }: {
    title: string;
    icon: IconName;
    description?: Snippet;
    actions?: Snippet;
  } = $props();
</script>

<div class="settings-entry">
  <div class="entry-text">
    <span class="entry-glyph"><Icon name={icon} size={19} /></span>
    <h3>{title}</h3>
    {#if description}
      <div class="entry-description">{@render description()}</div>
    {/if}
  </div>
  {#if actions}
    <div class="entry-actions">{@render actions()}</div>
  {/if}
</div>

<style>
  .settings-entry {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px 16px;
    min-width: 0;
    min-height: 56px;
    padding-block: 10px;
  }

  .entry-text {
    display: grid;
    grid-template-columns: 24px minmax(0, 1fr);
    column-gap: 12px;
    row-gap: 3px;
    flex: 1 1 10rem;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .entry-glyph {
    color: var(--ink-muted);
    display: grid;
    place-items: center;
  }

  h3 {
    font-size: var(--fs-3);
    font-weight: 500;
    line-height: 1.5;
  }

  .entry-description {
    grid-column: 2;
    color: var(--ink-faint);
    font-size: var(--fs-4);
    line-height: 1.5;
  }

  .entry-description:empty { display: none; }

  .entry-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
    min-width: 0;
    max-width: 100%;
    margin-inline-start: auto;
  }

  .entry-actions :global(.btn) {
    min-block-size: 34px;
    font-size: var(--fs-4);
    white-space: normal;
  }

  .entry-actions :global(.btn[aria-disabled="true"]) {
    color: var(--ink-muted);
    background: var(--surface-2);
    cursor: not-allowed;
  }

  @media (pointer: coarse) {
    .entry-actions :global(.btn) { min-block-size: 44px; }
  }
</style>
