// Run events → what the run view lists beside the canvas: steps, media clips and the approval.

import type { Decision, NodeManifest, RunEvent } from '$lib/api/types';
import { fileUrl, objectOf } from '$lib/previews/files';

type StepStatus = 'running' | 'waiting' | 'succeeded' | 'failed';

/** Match the engine's external action skip in test runs, preserving failures and pending states. */
export function stepStatus(status: StepStatus, trigger?: string, manifest?: Pick<NodeManifest, 'status' | 'sideEffect'>) {
  if (status !== 'succeeded') return status;
  if (manifest?.status === 'dryRun') return 'preview';
  return trigger === 'test' && manifest?.sideEffect === 'external' ? 'testOnly' : status;
}

export interface Step {
  nodeId: string;
  status: StepStatus;
  count?: number;
  ms?: number;
  costUsd?: number;
  error?: string;
}

/** A video or image a step produced. */
export interface Clip {
  key: string;
  nodeId: string;
  title: string;
  url: string;
  video: boolean;
}

export interface RunView {
  status: 'running' | 'waiting' | 'succeeded' | 'failed' | 'capped' | 'cancelled';
  trigger?: string;
  startedAt?: string;
  ms?: number;
  costUsd?: number;
  error?: string;
  /** Steps in the order they started. */
  steps: Step[];
  clips: Clip[];
  approvals: { id: string; nodeId: string; decision?: Decision; by?: string | null }[];
}

export const emptyView = (): RunView => ({ status: 'running', steps: [], clips: [], approvals: [] });

/** Folds one run event into the view. */
export function reduceView(v: RunView, e: RunEvent): RunView {
  const id = e.nodeId ?? '';
  const step = (patch: Partial<Step>): RunView => {
    const old = v.steps.find((s) => s.nodeId === id);
    const next: Step = { nodeId: id, status: 'running', ...old, ...patch };
    return { ...v, steps: old ? v.steps.map((s) => (s === old ? next : s)) : [...v.steps, next] };
  };
  switch (e.type) {
    case 'run.started':
      return { ...v, status: 'running', trigger: e.data.trigger, startedAt: e.ts };
    case 'node.started':
      return step({ status: 'running' });
    case 'node.succeeded':
      return step({ status: 'succeeded', count: e.data.count, ms: e.data.ms, costUsd: e.data.costUsd });
    case 'node.failed':
      return step({ status: 'failed', error: e.data.error });
    case 'node.waiting': {
      if (v.approvals.some((a) => a.id === e.data.approvalId)) return v;
      const approvals = [...v.approvals, { id: e.data.approvalId, nodeId: id }];
      return { ...step({ status: 'waiting' }), status: 'waiting', approvals };
    }
    case 'approval.decided': {
      const approvals = v.approvals.map((a) => a.id === e.data.approvalId
        ? { ...a, decision: e.data.decision, by: e.data.by } : a);
      const pending = approvals.filter((a) => !a.decision);
      return {
        ...step({ status: pending.some((a) => a.nodeId === id) ? 'waiting' : 'running' }),
        status: pending.length ? 'waiting' : 'running', approvals
      };
    }
    case 'node.items': {
      // Approvals and connectors pass files through. Keep the first producer for the gallery.
      const seen = new Set(v.clips.map((clip) => clip.key));
      const clips: Clip[] = [];
      for (const item of e.data.items) {
        for (const [name, file] of Object.entries(item.files ?? {})) {
          if (!file || seen.has(file.id)) continue;
          const video = file.mime.startsWith('video/');
          if (!video && !file.mime.startsWith('image/')) continue;
          seen.add(file.id);
          const product = objectOf(item)?.title;
          const label = typeof product === 'string' ? product : file.name;
          const ratio = /^clip_(\d+)x(\d+)$/.exec(name);
          const title = ratio ? `${label} · ${ratio[1]}:${ratio[2]}` : label;
          clips.push({ key: file.id, nodeId: id, title, url: fileUrl(file), video });
        }
      }
      return clips.length ? { ...v, clips: [...v.clips, ...clips] } : v;
    }
    case 'run.succeeded':
      return { ...v, status: 'succeeded', ms: e.data.ms, costUsd: e.data.costUsd };
    case 'run.failed':
      return { ...v, status: 'failed', error: e.data.error };
    case 'run.cancelled':
      return { ...v, status: 'cancelled' };
    case 'run.cap_reached':
      return { ...v, status: 'capped', error: `Spending cap reached (${e.data.cap})` };
    default:
      return v;
  }
}
