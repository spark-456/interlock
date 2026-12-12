import { describe, expect, it } from 'vitest';
import type { RunEvent } from '$lib/api/types';
import events from '$fixtures/streams/runs/run_fa.json';
import { emptyView, reduceView, stepStatus } from './run';

const replay = (evs: RunEvent[]) => evs.reduce(reduceView, emptyView());

describe('run view', () => {
  it('Q42 keeps each clip once under its producer when an approval and connectors reuse it', () => {
    const video = (id: string) => ({ id, name: id, bytes: 30, mime: 'video/mp4', previewUrl: null });
    const source = { video: video('source') };
    const cuts = { ...source, clip_9x16: video('vertical'), clip_1x1: video('square') };
    const output = (nodeId: string, files: typeof source): RunEvent => ({
      ts: '', seq: 1, runId: 'r', nodeId, type: 'node.items',
      data: { port: 'out', total: 2, items: Array(2).fill({ json: { title: 'Tote' }, files }) }
    });
    const resized = replay([output('video', source), output('resize', cuts)]);
    expect(resized.clips.map((c) => c.title)).toEqual(['Tote', 'Tote · 9:16', 'Tote · 1:1']);
    expect(resized.clips.at(-1)?.nodeId).toBe('resize');
    const approved = reduceView(resized, output('approval', cuts));
    expect(reduceView(approved, output('linkedin', cuts)).clips).toBe(resized.clips);
  });

  it('Q42 distinguishes simulated sends and preview-only connectors from real completed steps', () => {
    const external = { sideEffect: 'external', status: 'ready' } as const;
    expect(stepStatus('succeeded', 'test', external)).toBe('testOnly');
    expect(stepStatus('succeeded', 'schedule', external)).toBe('succeeded');
    expect(stepStatus('failed', 'test', external)).toBe('failed');
    expect(stepStatus('succeeded', 'schedule', { sideEffect: 'none', status: 'dryRun' })).toBe('preview');
  });

  it('folds the recorded run into steps, clips and the approval', () => {
    const v = replay(events as RunEvent[]);
    expect(v).toMatchObject({ status: 'succeeded', trigger: 'trigger.schedule', ms: 48200, costUsd: 0.011 });
    expect(v.steps).toHaveLength(18);
    expect(v.steps.every((s) => s.status === 'succeeded')).toBe(true);
    expect(v.steps.find((s) => s.nodeId === 'n_resize')?.count).toBe(9);
    expect(v.clips.map((c) => c.title)).toEqual(['Larkspur Linen Tote', 'Fieldnote Ceramic Mug', 'Meadow Soy Candle']);
    expect(v.clips.every((c) => c.video && c.url.endsWith('.mp4'))).toBe(true);
    expect(v.approvals).toEqual([{ id: 'apr_fa', nodeId: 'n_approve', decision: 'approve', by: 'Priya (Slack)' }]);
  });

  it('shows a waiting step and a failure', () => {
    const at = (seq: number, nodeId: string | null, type: string, data: object) =>
      ({ seq, ts: '2026-10-26T09:00:00Z', runId: 'r', nodeId, type, data }) as RunEvent;
    const waiting = replay([at(1, 'n_a', 'node.started', {}), at(2, 'n_a', 'node.waiting', { approvalId: 'apr_1' })]);
    expect(waiting.steps[0]?.status).toBe('waiting');
    expect(waiting.approvals).toEqual([{ id: 'apr_1', nodeId: 'n_a' }]);
    const failed = replay([at(1, 'n_a', 'node.failed', { error: 'boom', retryable: false }), at(2, null, 'run.failed', { error: 'n_a failed' })]);
    expect(failed.steps[0]).toMatchObject({ status: 'failed', error: 'boom' });
    expect(failed).toMatchObject({ status: 'failed', error: 'n_a failed' });
  });

  it('reads Waiting for approval until the decision', () => {
    const at = (seq: number, type: string, data: object) => ({ seq, ts: '', runId: 'r', nodeId: 'n_ok', type, data }) as unknown as RunEvent;
    const waiting = replay([at(1, 'node.waiting', { approvalId: 'apr_1' })]);
    expect(waiting.status).toBe('waiting');
    expect(reduceView(waiting, at(2, 'approval.decided', { approvalId: 'apr_1', decision: 'approve', by: null })).status).toBe('running');
  });

  it('Q42 keeps waiting for each item, even when siblings are decided in reverse order', () => {
    const base = { ts: '', runId: 'r', nodeId: 'n_ok' };
    const waiting = replay(['apr_1', 'apr_2'].map((approvalId, i) => ({
      ...base, seq: i + 1, type: 'node.waiting', data: { approvalId }
    })));
    const partial = reduceView(waiting, {
      ...base, seq: 3, type: 'approval.decided', data: { approvalId: 'apr_2', decision: 'reject', by: 'Priya' }
    });
    expect(partial.status).toBe('waiting');
    expect(partial.steps[0]?.status).toBe('waiting');
    const resumed = reduceView(partial, {
      ...base, seq: 4, type: 'approval.decided', data: { approvalId: 'apr_1', decision: 'approve', by: 'Dana' }
    });
    expect(resumed.status).toBe('running');
    expect(resumed.approvals.map((a) => a.decision)).toEqual(['approve', 'reject']);
    expect(reduceView(partial, { ...base, seq: 4, type: 'run.cancelled', data: {} }).status).toBe('cancelled');
  });
});
