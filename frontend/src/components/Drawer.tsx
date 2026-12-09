import { useEffect, useId, type ReactNode } from 'react';
import s from './Drawer.module.css';

export function Drawer({ open, title, onClose, children }: { open: boolean; title: string; onClose: () => void; children: ReactNode }) {
  const titleId = useId();
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <>
      <div className={s.scrim} onClick={onClose} aria-hidden="true" />
      <aside className={s.drawer} role="dialog" aria-modal="true" aria-labelledby={titleId}>
        <header className={s.head}>
          <h2 id={titleId}>{title}</h2>
          <button type="button" className={s.close} aria-label="Close" onClick={onClose}>×</button>
        </header>
        <div className={s.body}>{children}</div>
      </aside>
    </>
  );
}
