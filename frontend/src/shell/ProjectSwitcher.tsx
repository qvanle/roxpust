import { useEffect, useId, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { useMyProjects, type ProjectSummary } from '../app/projects';
import s from './ProjectSwitcher.module.css';

/**
 * The project switcher (FR-1.4.8, FR-1.4.10): my projects, last visited first, filtered as I type, archived ones in a
 * collapsed group of their own. One query, prefetched by the shell, so opening it costs no round trip (AC-1.N.5).
 */
export function ProjectSwitcher({ current, onNew }: { current: string | undefined; onNew: () => void }) {
  const projects = useMyProjects();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState('');
  const [showArchived, setShowArchived] = useState(false);
  const [active, setActive] = useState(0);
  const navigate = useNavigate();
  const input = useRef<HTMLInputElement>(null);
  const listId = useId();

  // The one I am in is the last visited, though the list may have been read before that visit was saved
  const all = [...(projects.data ?? [])].sort((a, b) => Number(b.key === current) - Number(a.key === current));
  const name = all.find((p) => p.key === current)?.name ?? current;
  const f = filter.trim().toLowerCase();
  const matches = (p: ProjectSummary) => !f || p.key.includes(f) || p.name.toLowerCase().includes(f);
  const live = all.filter((p) => p.state === 'active' && matches(p));
  const archived = all.filter((p) => p.state === 'archived' && matches(p));
  const archivedOpen = showArchived || (f !== '' && archived.length > 0);
  const choices = archivedOpen ? [...live, ...archived] : live;

  useEffect(() => {
    if (open) {
      setFilter('');
      setActive(0);
      input.current?.focus();
    }
  }, [open]);
  useEffect(() => setActive(0), [f]);

  const go = (p: ProjectSummary) => {
    setOpen(false);
    navigate(`/${p.key}`);
  };

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') setOpen(false);
    else if (e.key === 'ArrowDown') { e.preventDefault(); setActive((i) => Math.min(i + 1, choices.length - 1)); }
    else if (e.key === 'ArrowUp') { e.preventDefault(); setActive((i) => Math.max(i - 1, 0)); }
    else if (e.key === 'Enter' && choices[active]) { e.preventDefault(); go(choices[active]); }
  };

  const item = (p: ProjectSummary, i: number) => (
    <li key={p.key} id={`${listId}-${p.key}`} role="option" aria-selected={i === active}
      className={`${s.item} ${i === active ? s.on : ''}`} onMouseEnter={() => setActive(i)} onMouseDown={(e) => { e.preventDefault(); go(p); }}>
      <span className={s.name}>{p.name}</span>
      <span className={s.key}>{p.key}</span>
    </li>
  );

  return (
    <div className={s.wrap} onBlur={(e) => !e.currentTarget.contains(e.relatedTarget) && setOpen(false)}>
      <button type="button" className={s.trigger} aria-haspopup="listbox" aria-expanded={open} onClick={() => setOpen((o) => !o)}
        aria-label={current ? `Switch project, current: ${name}` : 'Switch project'}>
        {current ? name : 'Projects'} <span aria-hidden="true">▾</span>
      </button>
      {open && (
        <div className={s.panel} onKeyDown={onKey}>
          <input ref={input} className={s.filter} placeholder="Find a project" aria-label="Find a project" value={filter}
            role="combobox" aria-expanded="true" aria-controls={listId}
            aria-activedescendant={choices[active] ? `${listId}-${choices[active].key}` : undefined}
            onChange={(e) => setFilter(e.target.value)} />
          <ul id={listId} role="listbox" aria-label="Projects" className={s.list}>
            {live.map((p, i) => item(p, i))}
            {live.length === 0 && !archivedOpen && <li className={s.none}>{all.length ? 'No match' : 'You are not in any project yet'}</li>}
          </ul>
          {archived.length > 0 && (
            <div className={s.group}>
              <button type="button" className={s.groupHead} aria-expanded={archivedOpen} onClick={() => setShowArchived((v) => !v)}>
                {archivedOpen ? '▾' : '▸'} Archived ({archived.length})
              </button>
              {archivedOpen && <ul role="listbox" aria-label="Archived projects" className={s.list}>{archived.map((p, i) => item(p, live.length + i))}</ul>}
            </div>
          )}
          <button type="button" className={s.new} onClick={() => { setOpen(false); onNew(); }}>+ New project</button>
        </div>
      )}
    </div>
  );
}
