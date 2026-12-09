import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import s from './Search.module.css';

/** The search box in the top bar; "/" focuses it from anywhere outside a text field (FR-2.7.1). */
export function HeaderSearch({ projectKey }: { projectKey: string }) {
  const [q, setQ] = useState('');
  const navigate = useNavigate();
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== '/' || e.metaKey || e.ctrlKey || e.altKey) return;
      const t = e.target as HTMLElement | null;
      if (t && (t.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(t.tagName))) return;
      e.preventDefault();
      ref.current?.focus();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  return (
    <form role="search" aria-label="Search" onSubmit={(e) => {
      e.preventDefault();
      if (!q.trim()) return;
      navigate(`/${projectKey}/search?q=${encodeURIComponent(q.trim())}`);
      setQ('');
      ref.current?.blur();
    }}>
      <input ref={ref} type="search" className={s.box} aria-label="Search" placeholder="Search  /" value={q} onChange={(e) => setQ(e.target.value)} />
    </form>
  );
}
