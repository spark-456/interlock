<script lang="ts">
  // Templates gallery: ready-made flows; "Use template" copies one into the workspace and opens it.
  import { goto } from '$app/navigation';
  import { api, appNames as loadAppNames } from '$lib/api';
  import type { TemplateSummary } from '$lib/api/types';
  import AppTile from '$lib/design/AppTile.svelte';
  import Button from '$lib/design/Button.svelte';
  import Chip from '$lib/design/Chip.svelte';
  import EmptyState from '$lib/design/EmptyState.svelte';
  import Input from '$lib/design/Input.svelte';
  import { toast } from '$lib/design/toasts.svelte';
  import CardSkeleton from '$lib/design/CardSkeleton.svelte';
  import { filterTemplates, type TemplateFilter } from './templates';

  let templates = $state.raw<TemplateSummary[] | null>(null);
  let failed = $state(false);
  let appNames = $state<Record<string, string>>({});
  let using = $state<string | null>(null);
  let filter = $state<TemplateFilter>('all');
  let query = $state('');
  const shown = $derived(filterTemplates(templates ?? [], filter, query, appNames));
  const choices = [
    { id: 'all', label: 'All' },
    { id: 'automation', label: 'Automations' },
    { id: 'app', label: 'AI apps' }
  ] as const;

  function reset() {
    filter = 'all';
    query = '';
    document.getElementById('template-search')?.focus();
  }

  api.templates().then((t) => (templates = t), () => (failed = true));
  loadAppNames().then((names) => (appNames = names), () => {});

  async function use(t: TemplateSummary) {
    using = t.id;
    try {
      const flow = await api.useTemplate(t.id);
      await goto(`/flows/${flow.id}`);
    } catch (e) {
      toast(e instanceof Error ? e.message : 'Could not use the template.', 'error');
    } finally {
      using = null;
    }
  }
</script>

<svelte:head><title>Templates · Interlock</title></svelte:head>

<div class="page">
  <header>
    <div>
      <h1>Templates</h1>
      <p>Choose a flow to customize and connect to your apps.</p>
    </div>
    {#if templates?.length}
      <Input id="template-search" type="search" aria-label="Search templates" placeholder="Search by name, task or app" bind:value={query} />
    {/if}
  </header>

  {#if failed}
    <p role="alert" class="error">Could not load templates. Refresh to try again.</p>
  {:else if templates?.length}
    <div class="toolbar">
      <div role="group" aria-label="Filter templates">
        {#each choices as choice (choice.id)}
          <Chip kind="filter" selected={filter === choice.id} onclick={() => (filter = choice.id)}>{choice.label}</Chip>
        {/each}
      </div>
      <div>
        <span role="status">{shown.length} {shown.length === 1 ? 'template' : 'templates'}</span>
        {#if shown.length && (filter !== 'all' || query.trim())}
          <Button variant="ghost" size="s" icon="x" onclick={reset}>Reset filters</Button>
        {/if}
      </div>
    </div>
    <div class="grid">
      {#each shown as t (t.id)}
        <article class="card" aria-labelledby="title-{t.id}">
          {#if t.apps.length}
            <div class="apps" role="group" aria-label="Apps used">
              {#each t.apps as a (a)}<AppTile name={appNames[a] ?? a} size={28} />{/each}
            </div>
          {/if}
          <h2 id="title-{t.id}">{t.name}</h2>
          <p class="kind">{t.kind === 'app' ? 'AI app' : 'Automation'}</p>
          <p>{t.description}</p>
          <footer>
            {#if t.hasRecordedRun}<Chip kind="source" icon="play">Recorded run</Chip>{:else}<span></span>{/if}
            <Button variant="primary" aria-describedby="title-{t.id}" loading={using === t.id} disabled={!!using} onclick={() => use(t)}>Use template</Button>
          </footer>
        </article>
      {:else}
        <div class="empty">
          <EmptyState icon="search" title="No templates match" text="Try a different app or a shorter search.">
            {#snippet actions()}<Button onclick={reset}>Reset filters</Button>{/snippet}
          </EmptyState>
        </div>
      {/each}
    </div>
  {:else if templates}
    <EmptyState title="No templates yet" />
  {:else}
    <CardSkeleton count={6} label="Loading templates" />
  {/if}
</div>

<style>
  .page { max-width: var(--content-max); margin: 0 auto; padding: var(--s-8) var(--s-6) var(--s-10); display: flex; flex-direction: column; gap: var(--s-5); }
  header, .toolbar, .toolbar > div { display: flex; flex-wrap: wrap; gap: var(--s-2); align-items: center; }
  header, .toolbar { justify-content: space-between; }
  header { align-items: flex-end; gap: var(--s-4); }
  header :global(.field) { flex: 0 1 20rem; }
  .toolbar > div { min-height: var(--s-8); }
  .toolbar [role='status'] { color: var(--text-2); font: var(--t-small); }
  h1 { font: var(--t-h1); margin: 0; }
  header p { margin: var(--s-2) 0 0; color: var(--text-2); }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(min(100%, 300px), 1fr)); gap: var(--s-5); }
  .empty { grid-column: 1 / -1; }
  .card {
    display: flex; flex-direction: column; gap: var(--s-2); padding: var(--s-5);
    background: var(--card-gradient); border: 1px solid var(--border); border-radius: var(--r-panel); box-shadow: var(--shadow-pop-sm);
  }
  .apps { display: flex; flex-wrap: wrap; gap: var(--s-1); align-items: center; margin-bottom: var(--s-2); }
  h2 { font: var(--t-h3); margin: 0; }
  .kind { margin: 0; font: var(--t-small); color: var(--text-3); }
  .card > p:not(.kind) { margin: 0; color: var(--text-2); flex: 1; }
  footer { display: flex; flex-wrap: wrap; gap: var(--s-2); justify-content: space-between; align-items: center; margin-top: var(--s-3); }
  .error { color: var(--error-text); }
  @media (max-width: 767px) {
    .page { padding: var(--s-4); }
    header :global(.field) { flex-basis: 100%; }
    .toolbar > div:last-child { width: 100%; justify-content: space-between; }
  }
</style>
