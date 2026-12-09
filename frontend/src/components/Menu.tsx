import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import s from './Menu.module.css';

export type MenuItem =
  | { kind?: 'item'; label: string; onSelect: () => void; danger?: boolean }
  | { kind: 'check'; label: string; checked: boolean; onToggle: () => void }
  | { kind: 'heading'; label: string }
  | { kind: 'separator' };

/**
 * A button that opens a list of actions; arrow keys move between the actions, Escape closes (WAI-ARIA menu button).
 * Headings and separators group them; a check item toggles and keeps the menu open.
 */
export function Menu({ label, trigger, items, triggerClassName }: { label: string; trigger: ReactNode; items: MenuItem[]; triggerClassName?: string }) {
  const [open, setOpen] = useState(false);
  const id = useId();
  const list = useRef<HTMLUListElement>(null);
  const button = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (open) list.current?.querySelector<HTMLButtonElement>('button')?.focus();
  }, [open]);

  const close = () => { setOpen(false); button.current?.focus(); };
  const onKey = (e: React.KeyboardEvent) => {
    const buttons = Array.from(list.current?.querySelectorAll<HTMLButtonElement>('button') ?? []);
    const i = buttons.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape' && open) { e.stopPropagation(); close(); }
    if (e.key === 'ArrowDown') { e.preventDefault(); buttons[(i + 1) % buttons.length]?.focus(); }
    if (e.key === 'ArrowUp') { e.preventDefault(); buttons[(i - 1 + buttons.length) % buttons.length]?.focus(); }
    if (e.key === 'Home') { e.preventDefault(); buttons[0]?.focus(); }
    if (e.key === 'End') { e.preventDefault(); buttons[buttons.length - 1]?.focus(); }
  };

  return (
    <div className={s.wrap} onKeyDown={onKey} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}>
      <button ref={button} type="button" className={triggerClassName ?? s.trigger} aria-label={label} aria-haspopup="menu" aria-expanded={open} aria-controls={id}
        onClick={() => setOpen((o) => !o)}>
        {trigger}
      </button>
      {open && (
        <ul ref={list} id={id} role="menu" aria-label={label} className={s.menu}>
          {items.map((it, n) => {
            if (it.kind === 'separator') return <li key={`sep${n}`} role="separator" className={s.sep} />;
            if (it.kind === 'heading') return <li key={`h${n}`} role="presentation" className={s.heading}>{it.label}</li>;
            if (it.kind === 'check') return (
              <li key={it.label} role="none">
                <button type="button" role="menuitemcheckbox" aria-checked={it.checked} className={s.check} onClick={it.onToggle}>
                  <span aria-hidden="true" className={s.box}>{it.checked ? '✓' : ''}</span>{it.label}
                </button>
              </li>
            );
            return (
              <li key={it.label} role="none">
                <button type="button" role="menuitem" className={it.danger ? s.danger : undefined}
                  onClick={() => { setOpen(false); it.onSelect(); }}>{it.label}</button>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
