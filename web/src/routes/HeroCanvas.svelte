<script lang="ts">
  // The landing hero: the recorded Larkspur build replayed on the read-only canvas, looping. The
  // recording ships with the page, so it plays without a backend or a sign-in.
  import { onMount } from 'svelte';
  import type { BuildEvent } from '$lib/api/types';
  import NodeCard from '$lib/canvas/NodeCard.svelte';
  import EdgePath from '$lib/canvas/EdgePath.svelte';
  import { NODE_WIDTH, nodeHeight, bezier, verticalBezier } from '$lib/canvas/geometry';
  import { isTone, toneVars } from '$lib/canvas/categories';
  import recording from '$fixtures/streams/builds/bld_larkspur.json';
  import { initialBuildState, progress, reduce } from '$lib/canvas/buildState';
  import { cardViews, edgeViews, labelViews } from '$lib/canvas/views';
  import { clock } from '$lib/design/format';
  import StatusPill from '$lib/design/StatusPill.svelte';

  let build = $state.raw(initialBuildState());
  let timers: ReturnType<typeof setTimeout>[] = [];
  const reduced = typeof matchMedia !== 'undefined' && matchMedia('(prefers-reduced-motion: reduce)').matches;

  function play(events: BuildEvent[]) {
    timers = [];
    build = initialBuildState();
    if (reduced) {
      build = events.reduce(reduce, build);
      return;
    }
    const t0 = Date.parse(events[0]?.ts ?? '');
    for (const e of events) timers.push(setTimeout(() => (build = reduce(build, e)), (Date.parse(e.ts) - t0) / 2));
    const end = (Date.parse(events.at(-1)?.ts ?? '') - t0) / 2;
    timers.push(setTimeout(() => play(events), end + 6000));
  }

  onMount(() => {
    play(recording as BuildEvent[]);
    return () => timers.forEach(clearTimeout);
  });

  const cards = $derived(cardViews(build));
  // The replay cannot be panned or edited. Draw the recorded positions directly so
  // visitors only download the graph editor when they open an interactive canvas.
  const edges = $derived.by(() => {
    const byId = new Map(cards.map((card) => [card.id, card]));
    return edgeViews(build).flatMap((edge) => {
      const a = byId.get(edge.source);
      const b = byId.get(edge.target);
      if (!a || !b) return [];
      const d = edge.vertical
        ? verticalBezier(a.position.x + NODE_WIDTH / 2, a.position.y + nodeHeight(a.stats.length), b.position.x + NODE_WIDTH / 2, b.position.y)
        : bezier(a.position.x + NODE_WIDTH, a.position.y + nodeHeight(a.stats.length) / 2, b.position.x, b.position.y + nodeHeight(b.stats.length) / 2);
      return [{ ...edge, d }];
    });
  });
  const current = $derived(cards.findLast((card) => card.status === 'building') ?? cards.at(-1));
  const labels = $derived(labelViews(build, cards));
  const log = $derived(build.log.slice(-4));
</script>

<figure class="frame" aria-label="Interlock building the Larkspur Support assistant">
  <header>
    <span class="dots" aria-hidden="true"><i></i><i></i><i></i></span>
    <strong>Building {build.flow.name ?? 'Larkspur Support'}</strong>
    <StatusPill tone={build.status === 'ready' ? 'ready' : 'building'} label={build.status === 'ready' ? 'Ready' : `Building · ${clock(build.elapsed)}`} />
    <span class="url">interlock.example/build/larkspur</span>
  </header>
  <div class="canvas">
    <div class="graph">
      <svg aria-hidden="true">
        {#each edges as edge (edge.id)}
          <EdgePath d={edge.d} state={edge.state} vertical={edge.vertical} />
        {/each}
      </svg>
      {#each labels as label (label.text)}
        <span class="column" style:left="{label.x}px" style:top="{label.y}px">
          <i style:background={isTone(label.tone) ? toneVars(label.tone).icon : undefined}></i>{label.text}
        </span>
      {/each}
      {#each cards as card (card.id)}
        <div class="node" class:current={card === current} style:left="{card.position.x}px" style:top="{card.position.y}px">
          <NodeCard {card}>
            {#if card.showIn}<i class="il-handle input"></i>{/if}
            {#if card.showOut}<i class="il-handle output"></i>{/if}
          </NodeCard>
        </div>
      {/each}
    </div>
  </div>
  <figcaption class="log" aria-hidden="true">
    <span class="head"><strong>Build log</strong><span class="mono">{clock(build.elapsed)}</span></span>
    <span class="bar"><span style:width="{Math.round(progress(build) * 100)}%"></span></span>
    {#each log as l (l.t + l.text)}<span class="line"><span class="mono">{clock(l.t)}</span> {l.text}</span>{/each}
  </figcaption>
</figure>

<style>
  .frame {
    position: relative; margin: 0; overflow: hidden; border: 1px solid var(--border); border-radius: var(--r-panel);
    background: var(--surface); box-shadow: var(--shadow-lg);
  }
  header { display: flex; align-items: center; gap: var(--s-3); padding: var(--s-2) var(--s-4); border-bottom: 1px solid var(--border); font: var(--t-small); }
  .dots { display: flex; gap: var(--s-1); }
  .dots i { width: 8px; height: 8px; border-radius: 50%; background: var(--border-strong); }
  .url { margin-left: auto; color: var(--text-3); font-family: var(--font-mono); }
  .canvas {
    position: relative; height: 460px; overflow: hidden; pointer-events: none;
    background: radial-gradient(var(--dot-grid) 1px, transparent 1px) 0 0 / 16px 16px var(--bg);
  }
  .graph { transform-origin: top left; transform: translate(var(--s-6), 64px) scale(.8); }
  .graph svg { position: absolute; overflow: visible; }
  .column, .node { position: absolute; }
  .column {
    display: flex; align-items: center; gap: var(--s-2); color: var(--text-3);
    font: var(--t-small); font-weight: 700; text-transform: uppercase; letter-spacing: .06em;
  }
  .column i { width: 6px; height: 6px; border-radius: 2px; }
  .il-handle { position: absolute; top: 50%; transform: translateY(-50%); }
  .input { left: -5px; }
  .output { right: -5px; }
  .log {
    position: absolute; right: var(--s-5); bottom: var(--s-5); width: 300px; padding: var(--s-3) var(--s-4); display: flex; flex-direction: column; gap: var(--s-2);
    background: var(--surface); border: 1px solid var(--border); border-radius: var(--r-card); box-shadow: var(--shadow-pop); font: var(--t-small);
  }
  .head { display: flex; justify-content: space-between; }
  .bar { height: 4px; border-radius: 2px; background: var(--primary-track); overflow: hidden; }
  .bar span { display: block; height: 100%; background: var(--primary); transition: width var(--dur-panel) ease; }
  .line { color: var(--text-2); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .mono { font-family: var(--font-mono); color: var(--text-3); }
  @media (max-width: 767px) {
    .canvas { height: 344px; }
    .graph { transform: none; display: flex; justify-content: center; padding-top: var(--s-3); }
    .graph svg, .column, .node:not(.current) { display: none; }
    .node { position: static; transform: scale(.8); transform-origin: top; }
    .url { display: none; }
    .log { left: var(--s-3); right: var(--s-3); bottom: var(--s-3); width: auto; }
  }
</style>
