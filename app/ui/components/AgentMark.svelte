<script lang="ts">
  import { Bot } from '@lucide/svelte';
  // Lobe Icons, MIT. The notice is bundled at /licenses/lobe-icons.txt.
  import codex from './agent-marks/codex.png';
  import claude from './agent-marks/claude.png';
  import openCode from './agent-marks/opencode.png';
  import gemini from './agent-marks/gemini.png';
  import cursor from './agent-marks/cursor.png';
  import copilot from './agent-marks/githubcopilot.png';

  let { name }: { name: string } = $props();
  const marks = [
    { id:'codex', pattern:/codex/i, source:codex },
    { id:'claude', pattern:/claude/i, source:claude },
    { id:'opencode', pattern:/open[ -]?code/i, source:openCode },
    { id:'gemini', pattern:/gemini/i, source:gemini },
    { id:'cursor', pattern:/cursor/i, source:cursor },
    { id:'copilot', pattern:/copilot/i, source:copilot },
  ];
  const mark = $derived(marks.find(entry => entry.pattern.test(name)));
</script>

<span class="agent-mark" data-agent-mark={mark?.id ?? 'generic'} aria-hidden="true">
  {#if mark}
    <span class="agent-mark-mask" style:--agent-mark-image={`url("${mark.source}")`}></span>
  {:else}
    <Bot size={14} />
  {/if}
</span>

<style>
  .agent-mark { display: inline-grid; place-items: center; flex: none; width: 14px; height: 14px; }
  .agent-mark-mask { display: block; width: 100%; height: 100%; }
  .agent-mark-mask {
    background: currentColor;
    mask: var(--agent-mark-image) center / contain no-repeat;
  }
</style>
