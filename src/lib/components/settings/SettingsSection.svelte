<script lang="ts">
  import type { Snippet } from "svelte";

  let { id, title, children }: { id: string; title: string; children: Snippet } = $props();
</script>

<section class="settings-section" aria-labelledby={id}>
  <h2 {id}>{title}</h2>
  <div class="section-rows">
    {@render children()}
  </div>
</section>

<style>
  .settings-section { margin-block-end: 32px; }

  h2 {
    font-size: var(--fs-title);
    font-weight: 600;
    line-height: 1.4;
    margin-block-end: 12px;
  }

  .section-rows {
    min-width: 0;
    display: grid;
    gap: 4px;
  }
</style>
