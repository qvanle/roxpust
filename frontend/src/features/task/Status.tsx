import { Pill, type Tone } from '../../components/Pill';
import { STATUS_LABEL, type Story, type StoryStatus } from './api';
import s from './Task.module.css';

const TONE: Record<StoryStatus, Tone> = {
  idea: 'grey', refining: 'blue', ready: 'blue', specifying: 'amber', implementing: 'ember', review: 'amber', done: 'green',
};

/** A status as word, dot and colour, never colour alone. */
export function StatusPill({ status }: { status: StoryStatus }) {
  return <Pill tone={TONE[status]}>{STATUS_LABEL[status]}</Pill>;
}

/** The marks a card or row carries beside its status. */
export function StoryMarks({ story }: { story: Story }) {
  return (
    <>
      {story.blocked && <span className={s.blocked}>Blocked</span>}
      {story.waiting && <span className={s.waitingFor}>Waiting for {story.waiting.owner?.displayName ?? 'an Owner or Admin'}</span>}
      {story.overdue && <span className={s.overdue}>Overdue</span>}
    </>
  );
}
