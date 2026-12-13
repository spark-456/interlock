<script lang="ts">
  import { Handle, Position, type Node, type NodeProps } from '@xyflow/svelte';
  import NodeCard from './NodeCard.svelte';
  import type { CardView } from './types';

  let { data, selected = false, dragging = false, isConnectable = false }: NodeProps<Node<{ card: CardView }, 'card'>> =
    $props();
  const card = $derived(data.card);
</script>

<NodeCard {card} {selected} {dragging}>
  <Handle type="target" position={Position.Left} class="il-handle {card.showIn ? '' : 'hidden'}" isConnectable={isConnectable && card.showIn} />
  <Handle type="source" position={Position.Right} class="il-handle {card.showOut ? '' : 'hidden'}" isConnectable={isConnectable && card.showOut} />
  <Handle type="source" id="bottom" position={Position.Bottom} class="il-handle hidden" isConnectable={false} />
  <Handle type="target" id="top" position={Position.Top} class="il-handle hidden" isConnectable={false} />
</NodeCard>
