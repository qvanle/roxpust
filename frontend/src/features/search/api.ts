import { keepPreviousData, useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, type Schemas } from '../../api/call';

export type SearchHit = Schemas['SearchHit'];
export type SearchFilters = { type?: string; author?: string; status?: string; archived?: boolean };

/** Full-text search over the project's docs and stories (FR-2.7.1, FR-2.7.2). */
export function useSearch(key: string, q: string, f: SearchFilters) {
  return useQuery({
    queryKey: [key, 'doc', 'search', q, f] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/search', {
      params: { path: { key }, query: { q, type: f.type || undefined, author: f.author || undefined, status: f.status || undefined, archived: f.archived || undefined } },
    })).then((r) => r.items),
    enabled: q.trim().length > 0,
    placeholderData: keepPreviousData,
    retry: false,
  });
}
