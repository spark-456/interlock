<script lang="ts" module>
  import type { Item } from '$lib/api/types';
  import { brandFor } from '$lib/design/brands';
  import { objectOf } from './files';

  export const label = 'Posts';
  export const rank = 40;
  const record = (value: unknown): value is Record<string, unknown> =>
    !!value && typeof value === 'object' && !Array.isArray(value);

  function postOf(item: Item) {
    const dry = objectOf(item)?.dryRun;
    if (!record(dry) || dry.status !== 'dryRun' || typeof dry.platform !== 'string' || !dry.platform) return null;
    const preview = dry.preview;
    if (!record(preview) || typeof preview.text !== 'string') return null;
    const { text, options, media } = preview;
    const platform = dry.platform === 'linkedin' ? 'LinkedIn' : brandFor(dry.platform)?.title ?? dry.platform;
    const details: string[] = [];
    if (record(options)) {
      if (typeof options.visibility === 'string') details.push(`Visibility · ${options.visibility}`);
      if (typeof options.privacy === 'string') details.push(`Privacy · ${options.privacy}`);
      if (typeof options.coverAtSec === 'number') details.push(`Cover at ${options.coverAtSec}s`);
    }
    // Item JSON may be user-supplied. Only load a local FileStore ID or a bundled clip.
    const clip = record(media) && typeof media.previewUrl === 'string' && /^\/media\/[\w-]+\.mp4$/.test(media.previewUrl)
      ? media.previewUrl : null;
    const file = record(media) && typeof media.id === 'string' && /^[\w-]+$/.test(media.id)
      && typeof media.mime === 'string' && typeof media.name === 'string'
      ? { url: clip ?? `/api/files/${media.id}`, name: media.name, mime: media.mime } : null;
    return { platform, text, details, file };
  }

  export const match = (items: Item[]) => items.length > 0 && items.every((item) => !!postOf(item));
</script>

<script lang="ts">
  import AppTile from '$lib/design/AppTile.svelte';
  import Button from '$lib/design/Button.svelte';
  import StatusPill from '$lib/design/StatusPill.svelte';
  import { toast } from '$lib/design/toasts.svelte';

  let { items }: { items: Item[] } = $props();

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      toast('Post copied', 'success');
    } catch {
      toast('Couldn’t access the clipboard. Select the post text to copy it.', 'error');
    }
  }
</script>

{#each items.map(postOf) as post, i (i)}
  {#if post}
    <article aria-label="{post.platform} preview {i + 1}">
      <header>
        <AppTile name={post.platform} />
        <strong>{post.platform}</strong>
        <StatusPill label="Preview only" tone="warning" />
      </header>
      {#if post.text}<p dir="auto">{post.text}</p>{/if}
      {#if post.file}
        <figure>
          {#if post.file.mime.startsWith('video/')}
            <video src={post.file.url} controls muted playsinline preload="none" aria-label={post.file.name}></video>
          {:else if post.file.mime.startsWith('image/')}
            <img src={post.file.url} loading="lazy" alt={post.file.name} />
          {/if}
          <figcaption>{post.file.name}</figcaption>
        </figure>
      {/if}
      <footer>
        <span>{post.details.join(' · ')}</span>
        {#if post.text}<Button size="s" icon="copy" onclick={() => copy(post.text)}>Copy post</Button>{/if}
      </footer>
    </article>
  {/if}
{/each}

<style>
  article {
    display: flex; flex-direction: column; gap: var(--s-3); padding: var(--s-4);
    background: var(--card-gradient); border: 1px solid var(--border); border-radius: var(--r-panel);
    box-shadow: var(--shadow-pop-sm); overflow-wrap: anywhere;
  }
  header, footer { display: flex; flex-wrap: wrap; align-items: center; gap: var(--s-2); }
  strong { flex: 1; }
  p { margin: 0; font: var(--t-body); white-space: pre-wrap; }
  figure { display: flex; flex-direction: column; gap: var(--s-1); margin: 0; }
  video, img { width: 100%; max-height: 40vh; object-fit: contain; border-radius: var(--r-control); background: var(--surface-2); }
  footer, figcaption { color: var(--text-2); font: var(--t-caption); }
  footer { border-top: 1px solid var(--border); padding-top: var(--s-3); justify-content: space-between; }
</style>
