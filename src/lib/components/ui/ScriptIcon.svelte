<script lang="ts">
  import Icon from "./Icon.svelte";
  let { engine, compact = false }: { engine: string; compact?: boolean } = $props();
</script>

<span class={"file " + engine} class:compact aria-hidden="true">
  <span class="paper"></span>
  <span class="face">
    {#if engine === "job" || engine === "terminal" || engine === "ps"}
      <Icon name={engine === "job" ? "workflow" : "terminal"} size={19} />
    {:else}
      {engine.toUpperCase()}
    {/if}
  </span>
</span>

<style>
  .file {
    --hue: 231; width: 41px; height: 42px; position: relative; display: block; flex: none;
    filter: drop-shadow(0 3px 3px hsl(var(--hue) 70% 42% / 10%));
  }
  .compact { zoom: .74; }
  .js { --hue: 32; }
  .py { --hue: 212; }
  .ps, .sh { --hue: 246; }
  .job { --hue: 263; }
  .paper {
    position: absolute; inset: 3px 4px 3px 8px; border-radius: 7px 9px 7px 7px;
    background: linear-gradient(146deg, hsl(var(--hue) 100% 91%),hsl(var(--hue) 96% 79%));
    box-shadow: inset 0 1px 1px #fff9;
  }
  .paper::after {
    content: ""; position: absolute; top: -1px; right: -1px; width: 12px; height: 12px;
    background: linear-gradient(45deg, hsl(var(--hue) 90% 71%) 0%, hsl(var(--hue) 90% 75%) 50%, var(--surface) 51%);
    border-radius: 0 0 0 4px;
  }
  .face {
    color: #fff; position: absolute; left: 1px; bottom: 6px; min-width: 29px; height: 21px;
    display: grid; place-items: center; text-align: center; font: 750 12px/1 var(--sans); letter-spacing: .2px;
    background: linear-gradient(135deg, hsl(var(--hue) 93% 71%), hsl(var(--hue) 81% 58%));
    text-shadow: 0 1px 2px #28357c30; border-radius: 6px;
    box-shadow: inset 0 1px 0 #ffffff42, 0 2px 4px hsl(var(--hue) 77% 45% / 16%);
    transition: translate .26s var(--ease);
  }
  .js .face { background: linear-gradient(140deg,#ffb56e,#ee8c30); }
  .file :global(svg) { stroke-width: 1.8px; }
  :global(.identity:hover) .face { translate: -2px -2px; }
  :global(html[data-theme=dark]) .file { filter: brightness(.87); }
  @container (max-width: 480px) { .file:not(.compact) { display: none; } }
</style>
