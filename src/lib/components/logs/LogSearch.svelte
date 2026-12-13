<script lang="ts">
  import type { Snippet } from "svelte";
  import { hasModal } from "$lib/utils/modal-stack";
  import Icon from "../ui/Icon.svelte";

  let {
    value = $bindable(""),
    placeholder,
    onstep,
    children,
  }: {
    value: string;
    placeholder: string;
    onstep?: (direction: 1 | -1) => void;
    children?: Snippet;
  } = $props();

  let input: HTMLInputElement;

  function shortcut(event: KeyboardEvent) {
    if (event.defaultPrevented || event.isComposing || hasModal()) return;
    if (event.ctrlKey && !event.altKey && !event.shiftKey && event.key.toLowerCase() === "f") {
      event.preventDefault();
      input.focus();
      input.select();
    } else if (event.key === "F3" && onstep && value.trim()) {
      event.preventDefault();
      onstep(event.shiftKey ? -1 : 1);
    }
  }

  function keydown(event: KeyboardEvent) {
    if (event.isComposing) return;
    if (event.key === "Escape") {
      event.preventDefault();
      if (value) value = "";
      else input.blur();
    } else if (event.key === "Enter" && onstep && value.trim()) {
      event.preventDefault();
      onstep(event.shiftKey ? -1 : 1);
    }
  }
</script>

<svelte:window onkeydown={shortcut} />

<div class="search">
  <Icon name="search" size={17} />
  <input
    type="search"
    aria-label={placeholder}
    aria-keyshortcuts="Control+f"
    {placeholder}
    bind:value
    bind:this={input}
    onkeydown={keydown}
  />
  {#if value.trim()}
    {@render children?.()}
  {:else}
    <kbd>Ctrl F</kbd>
  {/if}
</div>

<style>
  .search {
    display: flex;
    align-items: center;
    flex: 1;
    min-width: 0;
    height: 35px;
    padding: 0 5px 0 10px;
    border-radius: var(--r-sm);
    background: var(--surface-2);
    color: var(--ink-faint);
  }
  .search:focus-within {
    outline: 2px solid var(--primary);
    outline-offset: -2px;
  }
  .search input {
    flex: 1;
    min-width: 0;
    min-height: 32px;
    padding: 0 7px;
    font-size: var(--fs-4);
    background: transparent;
    outline: none;
    box-shadow: none;
    border: 0;
  }
  kbd {
    font: 12px var(--sans);
    padding-inline: 6px;
  }
  @container (max-width: 660px) {
    kbd { display: none; }
  }
</style>
