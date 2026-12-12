import { expect, it } from 'vitest';
import type { Item } from '$lib/api/types';
import { previewsFor } from './index';
import { stepInput } from './files';

const labels = (items: Item[]) => previewsFor(items).map((p) => p.label);
const video = { id: 'file_1', mime: 'video/mp4', bytes: 10, name: 'clip.mp4', previewUrl: null };
const preview = { text: 'Ready for review', media: video, options: {} };

it('Q42 passes media to a single step without replacing the original files field', () => {
  const files = { clip_9x16: video };
  expect(stepInput({ json: { post: 'Hello' }, files })).toEqual({ post: 'Hello', files });
  expect(stepInput({ json: { files: 'my own data' }, files })).toEqual({ files: 'my own data' });
  expect(stepInput({ json: 'Hi', files })).toBe('Hi');
  expect(stepInput({ json: {}, files: {} })).toEqual({});
});

it('Q42 prioritises actual post previews over upstream text and files', () => {
  const items = ['instagram', 'tiktok', 'linkedin', 'x'].map((platform) => ({
    files: { video }, json: { text: 'Earlier script', dryRun: { platform, status: 'dryRun', preview } }
  }));
  expect(labels(items)).toEqual(['Posts', 'Videos', 'Text', 'JSON']);
});

it('Q42 leaves malformed, non-preview and mixed outputs to the other renderers', () => {
  const dryRun = { platform: 'x', status: 'dryRun', preview };
  const item = { files: {}, json: { dryRun } };
  expect(labels([item, { files: {}, json: {} }])).not.toContain('Posts');
  for (const invalid of [null, true, { ...dryRun, status: 'sent' }, { ...dryRun, preview: { text: 1 } }]) {
    expect(labels([{ files: {}, json: { dryRun: invalid } }])).toEqual(['JSON']);
  }
});
