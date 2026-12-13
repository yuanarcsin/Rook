<!-- 透明光带只在窗口铬层显现，不进入可操作内容。 -->
<svg class="sky" aria-hidden="true" viewBox="0 0 1200 800" preserveAspectRatio="none">
  <defs>
    <linearGradient id="mist" x1=".25" y1="0" x2=".78" y2=".88">
      <stop stop-color="#c4eaff" stop-opacity="0" />
      <stop offset=".48" stop-color="#accaff" stop-opacity=".25" />
      <stop offset="1" stop-color="#b5b2ff" stop-opacity=".03" />
    </linearGradient>
    <linearGradient id="edge" x1="0" y1="0" x2=".98" y2="0">
      <stop stop-color="#ffffff" stop-opacity="0" />
      <stop offset=".5" stop-color="#ffffff" stop-opacity=".85" />
      <stop offset="1" stop-color="#ffffff" stop-opacity="0" />
    </linearGradient>
  </defs>
  <path d="M186 96C535 -247 650 189 1160 -20Q970 56 821 23C502 -63 362 28 186 96Z" fill="url(#mist)"/>
  {#each Array(17) as _, i}
    <path d={"M210 113C520 " + (-143 + i*8) + " 780 " + (167 - i*6) + " 1080 -48"} fill="none" stroke="url(#edge)" stroke-width=".85"/>
  {/each}
  <path d="M-70 710C6 612 101 736 245 528V890H-70Z" fill="url(#mist)" />
  {#each Array(18) as _, i}
    <path d={"M-110 " + (663 + i*12) + "C28 " + (606 + i*3) + " 137 " + (778 - i*2) + " 268 505"} fill="none" stroke="url(#edge)" stroke-width=".85" opacity=".63"/>
  {/each}
</svg>

<style>
  .sky { position: absolute; inset: 0; pointer-events: none; width: 100%; height: 100%; z-index: -1; }
  :global(html[data-theme=dark]) .sky { opacity: .125; }
</style>
