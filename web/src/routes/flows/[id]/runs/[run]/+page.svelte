<script lang="ts">
  // Run view: the flow read-only on the canvas, animated from the run stream, beside the run's
  // summary, its approval, the clips it made and every step.
  import { onDestroy } from 'svelte';
  import { MediaQuery } from 'svelte/reactivity';
  import { page } from '$app/state';
  import { api, runEvents, type Approval, type Decision, type Flow, type NodeManifest } from '$lib/api';
  import NodeCanvas from '$lib/canvas/NodeCanvas.svelte';
  import NodeList from '$lib/canvas/NodeList.svelte';
  import { columnLabels } from '$lib/canvas/geometry';
  import { idleRun, reduceRun } from '$lib/canvas/runState';
  import { flowCards, flowEdges, groupViews } from '$lib/canvas/views';
  import { clock, usd } from '$lib/design/format';
  import Banner from '$lib/design/Banner.svelte';
  import Button from '$lib/design/Button.svelte';
  import StatusPill, { type PillTone } from '$lib/design/StatusPill.svelte';
  import TopBar from '$lib/design/TopBar.svelte';
  import { toast } from '$lib/design/toasts.svelte';
  import FriendlyError from '$lib/errors/FriendlyError.svelte';
  import Preview from '$lib/panel/Preview.svelte';
  import ApprovalCard from '../../../../approvals/ApprovalCard.svelte';
  import { emptyView, reduceView, stepStatus } from './run';

  const flowId = page.params.id ?? '';
  const runId = page.params.run ?? '';
  const speed = Number(page.url.searchParams.get('speed') ?? import.meta.env.VITE_FIXTURE_SPEED ?? 1) || 1;
  const mobile = new MediaQuery('max-width: 767px');

  let flow = $state.raw<Flow | null>(null);
  let manifests = $state.raw<NodeManifest[]>([]);
  let approvals = $state.raw<Approval[]>([]);
  let selected = $state<string | null>(null);
  let run = $state.raw(idleRun());
  let view = $state.raw(emptyView());

  api.flow(flowId).then((f) => (flow = f), () => {});
  api.nodes().then((c) => (manifests = c.nodes), () => {});
  let missing = $state(false);
  let cancelling = $state(false);
  const replay = $derived(view.trigger === 'replay');
  const sub = runEvents(runId, (e) => {
    run = reduceRun(run, e);
    view = reduceView(view, e);
  }, { speed, onError: () => (missing = true) });

  async function cancel() {
    cancelling = true;
    try {
      await api.cancelRun(runId);
    } catch (e) {
      toast((e as Error).message, 'error');
    } finally {
      cancelling = false;
    }
  }
  // A card can be picked before the run reaches its step; its details get focus once they appear.
  let focusing = $state<string | null>(null);
  function selectStep(id: string) {
    selected = focusing = id;
  }
  $effect(() => {
    if (focusing && view.steps.some((s) => s.nodeId === focusing)) {
      document.getElementById(`run-step-${focusing}`)?.focus();
      focusing = null;
    }
  });
  onDestroy(() => sub.close());

  // One inbox read can cover several items. A replay can reference another run's approval IDs.
  const missingApproval = $derived(view.status === 'waiting' && view.approvals.find(
    (a) => !a.decision && !approvals.some((entry) => entry.id === a.id)
  )?.id);
  let loadFailed = $state(false);
  $effect(() => {
    if (replay || !missingApproval) return;
    let stale = false;
    loadFailed = false;
    api.approvals().then((list) => {
      if (!stale) approvals = list.filter((a) => a.runId === runId && a.flowId === flowId);
    }, () => { if (!stale) loadFailed = true; });
    return () => { stale = true; };
  });

  function markDecided(id: string, decision: Decision, message: string) {
    approvals = approvals.map((a) => a.id === id
      ? { ...a, message, status: decision === 'approve' ? 'approved' : 'rejected', decidedBy: 'you' } : a);
  }

  const catalog = $derived(Object.fromEntries(manifests.map((m) => [m.typeId, m])));
  const cards = $derived(flow ? flowCards(flow, catalog, run) : []);
  const edges = $derived(flow ? flowEdges(flow, run) : []);
  const labels = $derived(flow ? columnLabels(cards, flow.groups) : []);
  const groups = $derived(flow ? groupViews(flow.groups, cards) : []);
  const name = (nodeId: string) => flow?.nodes.find((n) => n.id === nodeId)?.name ?? nodeId;
  // The gallery shows the last step that made media: the finished clips.
  const clips = $derived(view.clips.filter((c) => c.nodeId === view.clips.at(-1)?.nodeId));
  const manifestsByNode = $derived(Object.fromEntries((flow?.nodes ?? []).map((n) => [n.id, catalog[n.type]])));

  const RUN: Record<typeof view.status, [PillTone, string]> = {
    running: ['building', 'Running'],
    waiting: ['warning', 'Waiting for approval'],
    succeeded: ['ready', 'Succeeded'],
    failed: ['failed', 'Failed'],
    cancelled: ['waiting', 'Cancelled'],
    capped: ['warning', 'Cap reached']
  };
  const STEP: Record<ReturnType<typeof stepStatus>, [PillTone, string]> = {
    running: ['building', 'Running'],
    waiting: ['warning', 'Waiting for approval'],
    succeeded: ['ready', 'Done'],
    testOnly: ['waiting', 'Test only'],
    preview: ['warning', 'Preview only'],
    failed: ['failed', 'Failed']
  };
</script>

<svelte:head><title>{replay ? 'Replay' : 'Run'} · {flow?.name ?? 'Interlock'}</title></svelte:head>

{#snippet runActions()}
  {#if view.trigger && !replay && (view.status === 'running' || view.status === 'waiting')}
    <Button size="s" icon="stop" loading={cancelling} onclick={cancel}>Cancel run</Button>
  {/if}
{/snippet}

<div class="screen">
  <TopBar actions={runActions} mobileActions={runActions} title={replay ? 'Replay' : 'Run'} crumb={{ href: `/flows/${flowId}`, label: flow?.name ?? 'Flow' }} back="/flows/{flowId}">
    {#snippet status()}<StatusPill tone={RUN[view.status][0]} label={RUN[view.status][1]} size={26} />{/snippet}
  </TopBar>
  {#if missing}<p class="missing" role="alert">This run doesn't exist, or it belongs to another workspace.</p>{/if}
  <div class="body" class:review={!replay && view.approvals.length > 0}>
    <div class="stage">
      {#if flow && mobile.current}
        <div class="list-wrap"><NodeList {groups} onselect={selectStep} /></div>
      {:else if flow}
        <NodeCanvas {cards} {edges} {labels} />
      {/if}
    </div>
    <!-- svelte-ignore a11y_no_noninteractive_tabindex (a scrollable region must be keyboard reachable) -->
    <aside aria-label="Run details" tabindex="0">
      {#if replay}
        <p class="replay" role="note"><strong>Recorded run.</strong> Viewing this replay won’t send messages or publish posts.</p>
      {/if}
      <dl class="summary">
        <div><dt>Status</dt><dd>{RUN[view.status][1]}</dd></div>
        <div><dt>Started by</dt><dd>{view.trigger ?? '—'}</dd></div>
        <div><dt>Duration</dt><dd class="mono">{view.ms !== undefined ? clock(view.ms) : '—'}</dd></div>
        <div><dt>{replay ? 'Recorded cost' : 'Cost'}</dt><dd class="mono">{view.costUsd !== undefined ? usd(view.costUsd) : '—'}</dd></div>
      </dl>
      {#if view.status === 'capped'}
        <Banner kind="cap">{view.error}. The run stopped instead of spending more.</Banner>
      {:else if view.error}<FriendlyError error={view.error} />{/if}

      {#if missingApproval && loadFailed}
        <p role="alert">Couldn’t load pending requests. <a href="/approvals">Open approvals</a></p>
      {/if}
      {#each view.approvals as request (request.id)}
        {@const approval = approvals.find((a) => a.id === request.id)}
        {#if request.decision}
          <p class="decided" class:rejected={request.decision === 'reject'}>{request.decision === 'approve' ? 'Approved' : 'Rejected'}{request.by ? ` by ${request.by}` : ''} at “{name(request.nodeId)}”.</p>
        {:else if !replay && view.status === 'waiting' && approval}
          <ApprovalCard {approval} ondecided={(d, message) => markDecided(request.id, d, message)} />
        {/if}
      {/each}

      {#if clips.length}
        <section aria-label="Clips">
          <h2>Clips <span class="muted">{name(clips[0]!.nodeId)}</span></h2>
          <div class="clips">
            {#each clips as c (c.key)}
              <figure>
                {#if c.video}<video src={c.url} controls muted playsinline preload="none" aria-label={c.title}></video>
                {:else}<img src={c.url} alt={c.title} loading="lazy" />{/if}
                <figcaption>{c.title}</figcaption>
              </figure>
            {/each}
          </div>
        </section>
      {/if}

      <section aria-label="Steps">
        <h2>Steps</h2>
        <ol class="steps">
          {#each view.steps as s (s.nodeId)}
            {@const status = stepStatus(s.status, view.trigger, manifestsByNode[s.nodeId])}
            <li id="run-step-{s.nodeId}" data-step={s.nodeId} data-selected={selected === s.nodeId} tabindex="-1">
              <div class="row">
                <span class="name">{name(s.nodeId)}</span>
                <StatusPill tone={STEP[status][0]} label={STEP[status][1]} />
              </div>
              {#if s.status === 'succeeded'}
                {@const output = `${s.nodeId}:out`}
                <span class="meta mono">{s.count} {s.count === 1 ? 'item' : 'items'} · {clock(s.ms ?? 0)}{s.costUsd ? ` · ${usd(s.costUsd)}` : ''}</span>
                {#if status === 'preview' && run.items[output]?.length}
                  <Preview items={run.items[output] ?? []} total={run.counts[output]} />
                {/if}
              {:else if s.error && s.error !== view.error}
                <FriendlyError error={s.error} />
              {/if}
            </li>
          {:else}
            <li class="muted">Waiting for the run to start…</li>
          {/each}
        </ol>
      </section>
    </aside>
  </div>
</div>

<style>
  .missing { margin: var(--s-4); color: var(--error-text); }
  .replay { margin: 0; padding: var(--s-3); border-radius: var(--r-card); background: var(--surface-2); font: var(--t-small); }
  .screen { display: flex; flex-direction: column; height: 100vh; min-height: 0; }
  .body { flex: 1 1 auto; min-height: 0; display: flex; }
  .stage { position: relative; flex: 1 1 auto; min-width: 0; overflow: hidden; }
  .list-wrap { max-width: 520px; margin: 0 auto; padding: var(--s-6) var(--s-4); }
  aside {
    width: 380px; flex: none; overflow-y: auto; padding: var(--s-5); display: flex; flex-direction: column; gap: var(--s-5);
    background: var(--surface); border-left: 1px solid var(--border);
  }
  .summary { display: grid; grid-template-columns: 1fr 1fr; gap: var(--s-3); margin: 0; }
  dt { color: var(--text-3); font: var(--t-small); }
  dd { margin: var(--s-1) 0 0; color: var(--text); }
  .mono { font-family: var(--font-mono); }
  h2 { font: var(--t-h3); margin: 0 0 var(--s-3); }
  .muted { color: var(--text-3); font: var(--t-small); }
  .decided { margin: 0; padding: var(--s-3) var(--s-4); border-radius: var(--r-card); background: var(--success-soft); color: var(--success-text); }
  .rejected { background: var(--error-soft); color: var(--error-text); }
  .clips { display: grid; grid-template-columns: repeat(auto-fill, minmax(100px, 1fr)); gap: var(--s-3); }
  figure { margin: 0; display: flex; flex-direction: column; gap: var(--s-1); }
  video, img { width: 100%; aspect-ratio: 9 / 16; object-fit: contain; border-radius: var(--r-card); background: var(--surface-4); }
  figcaption { font: var(--t-small); color: var(--text-2); }
  .steps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; }
  .steps li { padding: var(--s-2) 0; border-bottom: 1px solid var(--border); display: flex; flex-direction: column; gap: var(--s-1); }
  .steps li[data-selected='true'] { background: var(--primary-soft); border-radius: var(--r-card); padding-inline: var(--s-2); }
  .row { display: flex; justify-content: space-between; align-items: center; gap: var(--s-2); }
  .name { font-weight: 600; }
  .meta { font: var(--t-small); color: var(--text-3); }
  @media (max-width: 767px) {
    .body { flex-direction: column; overflow-y: auto; }
    .review aside { order: -1; }
    .body { padding-bottom: var(--tabbar); }
    .stage { flex: none; overflow: visible; }
    aside { width: auto; border-left: 0; border-top: 1px solid var(--border); overflow: visible; }
  }
</style>
