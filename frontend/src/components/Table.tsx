import type { ReactNode } from 'react';
import s from './Table.module.css';

export type Column<T> = { key: string; header: string; cell: (row: T) => ReactNode };

export function Table<T>({ columns, rows, rowKey, empty = 'Nothing here yet', caption }: {
  columns: Column<T>[]; rows: T[]; rowKey: (row: T) => string; empty?: string; caption?: string;
}) {
  return (
    <table className={s.table}>
      {caption && <caption className="sr-only">{caption}</caption>}
      <thead>
        <tr>{columns.map((c) => <th key={c.key} scope="col">{c.header}</th>)}</tr>
      </thead>
      <tbody>
        {rows.length === 0 ? (
          <tr><td colSpan={columns.length} className={s.empty}>{empty}</td></tr>
        ) : rows.map((r) => (
          <tr key={rowKey(r)}>{columns.map((c) => <td key={c.key}>{c.cell(r)}</td>)}</tr>
        ))}
      </tbody>
    </table>
  );
}
