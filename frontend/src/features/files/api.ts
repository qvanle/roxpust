// Files on docs and stories (card #221, FR-2.7.5, FR-2.7.6, FR-3.1.9): the app signs, the browser sends the bytes straight
// to private storage and reads them back through a short-lived redirect. No size limit is set here.
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { ApiError, call, type Schemas } from '../../api/call';
import { BASE } from '../../app/base';

export type Attachment = Schemas['Attachment'];
export type OwnerType = Schemas['FileOwnerType'];

/** Where a file is read: the app checks access, then redirects to storage for 5 minutes (FR-2.7.6). */
export function fileUrl(projectKey: string, id: string) {
  return `${BASE}api/v1/projects/${encodeURIComponent(projectKey)}/files/${id}`;
}

export function formatSize(n: number) {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(n < 10 * 1024 ? 1 : 0)} KB`;
  return `${(n / 1024 / 1024).toFixed(n < 10 * 1024 * 1024 ? 1 : 0)} MB`;
}

// under the owner's topic, so the project's live channel refreshes the list (TD-3 Live channels)
export const fileKeys = { owner: (key: string, type: OwnerType, id: string) => [key, type, 'files', id] as const };

/** Asks for a slot, PUTs the file to the signed storage URL, then tells the app it has arrived. */
export async function uploadFile(projectKey: string, ownerType: OwnerType, ownerId: string, file: File): Promise<Attachment> {
  const path = { key: projectKey };
  const slot = await call(api.POST('/v1/projects/{key}/files', {
    params: { path },
    body: { ownerType, ownerId, name: file.name || 'file', mime: file.type, size: file.size },
  }));
  let res: Response;
  try {
    res = await fetch(slot.url, { method: slot.method, headers: slot.headers, body: file });
  } catch {
    throw new ApiError(503, 'storage.unavailable', 'File storage could not be reached; try again');
  }
  if (!res.ok) {
    // storage answers in S3 XML: its message says why (too large, expired, refused)
    const text = await res.text().catch(() => '');
    const why = /<Message>([^<]*)<\/Message>/.exec(text)?.[1];
    throw new ApiError(res.status, 'storage.refused', why ? `Storage refused the file: ${why}` : `Storage refused the file (${res.status})`);
  }
  return call(api.POST('/v1/projects/{key}/files/{file}/complete', { params: { path: { ...path, file: slot.id } } }));
}

export function useFiles(projectKey: string, ownerType: OwnerType, ownerId: string) {
  return useQuery({
    queryKey: fileKeys.owner(projectKey, ownerType, ownerId),
    queryFn: () => call(api.GET('/v1/projects/{key}/files', { params: { path: { key: projectKey }, query: { ownerType, ownerId } } })).then((r) => r.items),
    enabled: !!ownerId,
  });
}

export function useDetach(projectKey: string, ownerType: OwnerType, ownerId: string) {
  const qc = useQueryClient();
  return async (id: string) => {
    await call(api.DELETE('/v1/projects/{key}/files/{file}', { params: { path: { key: projectKey, file: id } } }));
    await qc.invalidateQueries({ queryKey: fileKeys.owner(projectKey, ownerType, ownerId) });
  };
}
