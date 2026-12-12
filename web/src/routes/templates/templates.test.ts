import { expect, it } from 'vitest';
import type { TemplateSummary } from '$lib/api/types';
import { filterTemplates } from './templates';

const templates: TemplateSummary[] = [
  { id: 'launch', name: 'Launch posts', description: 'Review a draft.', apps: ['x', 'sheets'], kind: 'automation', hasRecordedRun: false },
  { id: 'inbox', name: 'Inbox', description: 'Review text.', apps: [], kind: 'app', hasRecordedRun: true },
  { id: 'notes', name: 'Meeting notes', description: 'Send a summary.', apps: ['slack'], kind: 'automation', hasRecordedRun: false }
];

it('Q43 filters by kind and keeps the catalog order when search is clear', () => {
  expect(filterTemplates(templates, 'all', '  ', {})).toEqual(templates);
  expect(filterTemplates(templates, 'automation', '', {}).map((t) => t.id)).toEqual(['launch', 'notes']);
  expect(filterTemplates(templates, 'app', 'Review', {}).map((t) => t.id)).toEqual(['inbox']);
  expect(filterTemplates(templates, 'app', 'launch', {})).toEqual([]);
});

it('Q43 matches words across the title, description, app keys and display names', () => {
  expect(filterTemplates(templates, 'all', '  NOTES  summary  Slack ', {})).toEqual([templates[2]]);
  expect(filterTemplates(templates, 'automation', 'google sheet', { sheets: 'Google Sheets' })).toEqual([templates[0]]);
  expect(filterTemplates(templates, 'all', 'X', {})).toEqual([templates[0]]);
});
