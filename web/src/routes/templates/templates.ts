import type { FlowKind, TemplateSummary } from '$lib/api/types';

export type TemplateFilter = 'all' | FlowKind;

/** Match all search terms across the card and its apps, keeping catalog order. */
export function filterTemplates(templates: TemplateSummary[], filter: TemplateFilter, query: string, names: Record<string, string>) {
  const words = query.toLowerCase().trim().split(/\s+/).filter(Boolean);
  return templates.filter((t) => {
    if (filter !== 'all' && t.kind !== filter) return false;
    if (!words.length) return true;
    const text = [t.name, t.description, ...t.apps, ...t.apps.map((key) => names[key])].join(' ').toLowerCase();
    // A one-letter name like X should match a whole word, so "inbox" stays out of the results.
    return words.every((word) => word.length === 1 ? text.split(/[^\p{L}\p{N}]+/u).includes(word) : text.includes(word));
  });
}
