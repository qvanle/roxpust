import s from './Avatar.module.css';

export function initials(name: string): string {
  const parts = name.trim().split(/\s+/).filter(Boolean);
  if (parts.length === 0) return '?';
  const first = parts[0][0] ?? '';
  const last = parts.length > 1 ? parts[parts.length - 1][0] : (parts[0][1] ?? '');
  return (first + last).toUpperCase();
}

export function Avatar({ name, src, size = 'md' }: { name: string; src?: string | null; size?: 'sm' | 'md' | 'lg' }) {
  return (
    <span className={`${s.avatar} ${s[size]}`} title={name}>
      {src ? <img src={src} alt="" className={s.img} /> : <span aria-hidden="true">{initials(name)}</span>}
      <span className="sr-only">{name}</span>
    </span>
  );
}
