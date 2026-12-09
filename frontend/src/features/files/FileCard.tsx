import { fileUrl, formatSize } from './api';
import s from './Files.module.css';

/** A file as a card: name, size and a download link (FR-2.7.5). */
export function FileCard({ projectKey, id, name, size, onRemove }: { projectKey: string; id: string; name: string; size?: number | null; onRemove?: () => void }) {
  return (
    <span className={s.card} data-file={id}>
      <span aria-hidden>📎</span>
      <span className={s.name}>{name}</span>
      {size != null && <span className={s.size}>{formatSize(size)}</span>}
      <a href={fileUrl(projectKey, id)} download={name} aria-label={`Download ${name}`}>Download</a>
      {onRemove && <button type="button" className={s.remove} onClick={onRemove} aria-label={`Remove ${name}`}>Remove</button>}
    </span>
  );
}
