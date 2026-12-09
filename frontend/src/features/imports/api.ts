// Imports with a preview (FR-2.9, FR-3.8): upload, look, then commit or cancel.
import { api, getCsrfToken } from '../../api/client';
import { ApiError, call, type Schemas } from '../../api/call';
import { BASE } from '../../app/base';

export type Import = Schemas['Import'];

/** Imports are read by the app, so they keep a limit: 100 MB, meaning 100 MiB (FR-2.9). */
export const MAX_BYTES = 100 * 1024 * 1024;
export const TOO_LARGE = 'Files are limited to 100 MB';

export async function startImport(projectKey: string, kind: 'markdown' | 'csv', input: { file?: File; text?: string }, fields: Record<string, string> = {}): Promise<Import> {
  if (input.file && input.file.size > MAX_BYTES) throw new ApiError(413, 'file.too_large', TOO_LARGE);
  const form = new FormData();
  form.append('kind', kind);
  for (const [k, v] of Object.entries(fields)) form.append(k, v);
  if (input.file) form.append('file', input.file, input.file.name);
  if (input.text) form.append('text', input.text);
  const res = await fetch(`${BASE}api/v1/projects/${encodeURIComponent(projectKey)}/imports`, {
    method: 'POST', body: form, credentials: 'same-origin', headers: { 'X-CSRF-Token': getCsrfToken(), Accept: 'application/json' },
  });
  const body = await res.json().catch(() => ({}));
  if (!res.ok) throw new ApiError(res.status, body.code ?? 'server.error', body.detail);
  return body as Import;
}

const path = (key: string, id: string) => ({ params: { path: { key, import: id } } });

export const commitImport = (key: string, id: string, body: Schemas['ImportCommit'] = {}) =>
  call(api.POST('/v1/projects/{key}/imports/{import}/commit', { ...path(key, id), body }));

export const cancelImport = (key: string, id: string) => call(api.DELETE('/v1/projects/{key}/imports/{import}', path(key, id)));

export const mapImport = (key: string, id: string, mapping: Record<string, string>) =>
  call(api.PUT('/v1/projects/{key}/imports/{import}/mapping', { ...path(key, id), body: { mapping } }));
