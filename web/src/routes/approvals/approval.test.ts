import { describe, expect, it } from 'vitest';
import { editableText, postClips, withText } from './approval';

describe('approval text', () => {
  it('Q42 keeps an empty post editable instead of approving the narration', () => {
    expect(editableText({ text: 'Voiceover', post: '' })).toEqual({ field: 'post', text: '' });
  });

  it('Q42 edits the social post and leaves the narration and files intact', () => {
    const item = { text: 'Voiceover', post: 'Launch day', files: { clip_9x16: { id: 'file_a' } } };
    const edit = editableText(item)!;
    expect(edit).toEqual({ field: 'post', text: 'Launch day' });
    expect(withText(item, edit, 'Out now')).toEqual({ ...item, post: 'Out now' });
  });

  it('Q42 shows only local finished cuts, ignoring external URLs and invalid file ids', () => {
    const clip = { mime: 'video/mp4', id: 'file_123', previewUrl: 'https://example.com/track' };
    expect(postClips({ files: {
      video: clip, clip_9x16: clip, clip_1x1: { ...clip, id: '../foo' }, clip_16x9: { ...clip, mime: 'text/html' }
    } })).toEqual([{ label: '9:16', src: '/api/files/file_123' }]);
    expect(postClips(null)).toEqual([]);
  });

  it('edits the answer of an agent item, keeping the rest', () => {
    const item = { message: 'I want to cancel', answer: 'Sorry to hear that.', activity: [{ tool: 'search' }] };
    const edit = editableText(item)!;
    expect(edit).toEqual({ field: 'answer', text: 'Sorry to hear that.' });
    expect(withText(item, edit, 'We are sorry.')).toEqual({ ...item, answer: 'We are sorry.' });
  });

  it('edits a text payload as it is', () => {
    const edit = editableText('Hello')!;
    expect(withText('Hello', edit, 'Hi')).toBe('Hi');
  });

  it('Q45 edits the support draft field used by Gmail and the reply log', () => {
    expect(editableText({ body: '' })).toEqual({ field: 'body', text: '' });
    const draft = { body: 'Send a photo.' };
    const edit = editableText(draft)!;
    expect(edit).toEqual({ field: 'body', text: draft.body });
    expect(withText(draft, edit, 'Please send a photo.')).toEqual({ body: 'Please send a photo.' });
  });

  it('has nothing to edit as text in other payloads', () => {
    expect(editableText({ count: 3 })).toBeNull();
    expect(editableText(null)).toBeNull();
  });
});
