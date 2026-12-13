<script lang="ts">
  // Edge: cubic bezier (DESIGN.md). ready = solid grey, queued = dashed light grey,
  // active = teal base + animated primary dash, failed = red. Vertical edges are dotted links.
  // A run's item count sits on the curve's midpoint.
  import EdgePath from './EdgePath.svelte';
  import { EdgeLabel, type Edge, type EdgeProps } from '@xyflow/svelte';
  import { bezier, verticalBezier } from './geometry';
  import type { EdgeView } from './types';

  let { sourceX, sourceY, targetX, targetY, data }: EdgeProps<Edge<{ view: EdgeView }, 'flow'>> = $props();
  const view = $derived(data?.view);
  const d = $derived(view?.vertical ? verticalBezier(sourceX, sourceY, targetX, targetY) : bezier(sourceX, sourceY, targetX, targetY));
  const state = $derived(view?.state ?? 'ready');
</script>

<EdgePath {d} {state} vertical={view?.vertical} />
{#if view?.count !== undefined}
  <EdgeLabel x={(sourceX + targetX) / 2} y={(sourceY + targetY) / 2} transparent>
    <span class="count" data-testid="edge-count">{view.count} {view.count === 1 ? 'item' : 'items'}</span>
  </EdgeLabel>
{/if}

<style>
  .count {
    display: inline-block; padding: 1px 6px; border-radius: 999px; background: var(--surface); border: 1px solid var(--border);
    font: 500 11px/16px var(--font-mono); color: var(--text-2);
  }
</style>
