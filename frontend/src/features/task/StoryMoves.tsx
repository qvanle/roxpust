// Moving a story: status (with the gate rules, FR-3.2), sprint (FR-3.3.4) and rank (FR-3.4.9), from a drag or from the
// keyboard-friendly Move to… menu (FR-3.4.10). A refused move says why, and the lists refetch to show the real place.
import { useState, type ReactNode } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import type { MenuItem } from '../../components/Menu';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import { STATUSES, STATUS_LABEL, moveStatus, place, sprintKeys, storyKeys, type Placement, type Sprint, type Story, type StoryStatus } from './api';

export type StoryMoves = {
  status: (story: Story, to: StoryStatus) => void;
  place: (story: Story, to: Placement) => void;
  /** The back-move dialog, to render once. */
  dialog: ReactNode;
};

export function useStoryMoves(key: string): StoryMoves {
  const qc = useQueryClient();
  const toast = useToast();
  const [back, setBack] = useState<{ story: Story; to: StoryStatus } | null>(null);
  const [comment, setComment] = useState('');
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: storyKeys.all(key) });
    void qc.invalidateQueries({ queryKey: sprintKeys.all(key) });
    void qc.invalidateQueries({ queryKey: [key, 'approval'] });
  };
  const fail = (e: unknown) => { toast(message(e), 'error'); refresh(); };

  const send = (story: Story, to: StoryStatus, note?: string) => moveStatus(key, story, to, note).then((r) => {
    if (r.approval) toast(`${story.ref} waits for ${r.approval.owner?.displayName ?? 'an Owner or Admin'} to approve ${STATUS_LABEL[to]}`);
    else toast(`${story.ref} moved to ${STATUS_LABEL[to]}`);
    refresh();
  }, fail);

  const status = (story: Story, to: StoryStatus) => {
    if (to === story.status) return;
    if (STATUSES.indexOf(to) < STATUSES.indexOf(story.status)) {   // back needs a comment (FR-3.2.7)
      setComment('');
      setBack({ story, to });
      return;
    }
    void send(story, to);
  };

  const placeIt = (story: Story, to: Placement) => { void place(key, story, to).then(refresh, fail); };

  const dialog = back && (
    <Dialog open title={`Move ${back.story.ref} back to ${STATUS_LABEL[back.to]}`} onClose={() => setBack(null)}
      footer={<>
        <Button onClick={() => setBack(null)}>Cancel</Button>
        <Button variant="primary" disabled={!comment.trim()}
          onClick={() => { void send(back.story, back.to, comment.trim()); setBack(null); }}>Move back</Button>
      </>}>
      <label className={f.field}>
        <span className={f.label}>Why it goes back</span>
        <textarea className={f.input} style={{ height: 90, padding: 8 }} value={comment} maxLength={2000} onChange={(e) => setComment(e.target.value)} />
        <span className={f.hint}>Posted as a comment on the story; a move waiting for approval is cancelled.</span>
      </label>
    </Dialog>
  );

  return { status, place: placeIt, dialog };
}

/** Move to…: every other status, every other open sprint or the backlog, and the top or bottom of its list. */
export function moveItems(moves: StoryMoves, story: Story, sprints: Sprint[]): MenuItem[] {
  return [
    ...STATUSES.filter((x) => x !== story.status).map((x) => ({ label: `Status: ${STATUS_LABEL[x]}`, onSelect: () => moves.status(story, x) })),
    ...sprints.filter((sp) => sp.state !== 'closed' && sp.id !== story.sprintId)
      .map((sp) => ({ label: `Sprint: ${sp.title}`, onSelect: () => moves.place(story, { kind: 'plan', sprintId: sp.id }) })),
    ...(story.sprintId ? [{ label: 'Back to the backlog', onSelect: () => moves.place(story, { kind: 'plan', sprintId: null }) }] : []),
    { label: 'Rank: top', onSelect: () => moves.place(story, { kind: 'rank', to: 'top' }) },
    { label: 'Rank: bottom', onSelect: () => moves.place(story, { kind: 'rank', to: 'bottom' }) },
  ];
}
