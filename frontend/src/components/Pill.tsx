import s from './Pill.module.css';

export type Tone = 'green' | 'blue' | 'ember' | 'amber' | 'red' | 'grey';

/** A status is never colour alone: shape (dot), colour and a word (SPEC §3, WCAG 1.4.1). */
export function Pill({ tone = 'grey', children, dot = true }: { tone?: Tone; children: string; dot?: boolean }) {
  return (
    <span className={`${s.pill} ${s[tone]}`}>
      {dot && <span className={s.dot} aria-hidden="true" />}
      {children}
    </span>
  );
}
