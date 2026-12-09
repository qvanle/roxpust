import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, type Schemas } from '../../api/call';

export type DocNode = Schemas['DocNode'];
export type Doc = Schemas['Doc'];
export type DocType = Schemas['DocType'];

/**
 * Wiki queries live under [key, 'doc', …], so any doc.* event on the project's stream refetches them
 * (app/events.ts): the tree, open docs and Recent stay current without a reload (FR-2.1.6, FR-2.8.8).
 */
export const docKeys = {
  all: (key: string) => [key, 'doc'] as const,
  tree: (key: string) => [key, 'doc', 'tree'] as const,
  recent: (key: string) => [key, 'doc', 'recent'] as const,
  one: (key: string, ref: string) => [key, 'doc', 'one', ref] as const,
  activity: (key: string, ref: string) => [key, 'doc', 'activity', ref] as const,
};

export function useDocTree(key: string) {
  return useQuery({
    queryKey: docKeys.tree(key),
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/tree', { params: { path: { key } } })),
    staleTime: 10_000,
  });
}

export function useRecentDocs(key: string, enabled: boolean) {
  return useQuery({
    queryKey: docKeys.recent(key),
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/recent', { params: { path: { key } } })).then((d) => d.items),
    enabled,
  });
}

/** One doc's metadata, as JSON (the same operation serves Markdown to API clients that ask for it, FR-2.8.2). */
export function getDoc(key: string, doc: string): Promise<Doc> {
  return call(api.GET('/v1/projects/{key}/docs/{doc}', { params: { path: { key, doc } }, headers: { Accept: 'application/json' } })) as Promise<Doc>;
}

export function useDoc(key: string, ref: string | undefined) {
  return useQuery({
    queryKey: docKeys.one(key, ref ?? ''),
    queryFn: () => getDoc(key, ref!),
    enabled: !!ref,
    retry: false,
  });
}

export function useDocActivity(key: string, ref: string, enabled: boolean) {
  return useQuery({
    queryKey: docKeys.activity(key, ref),
    queryFn: () => call(api.GET('/v1/projects/{key}/docs/{doc}/activity', { params: { path: { key, doc: ref }, query: { limit: 50 } } })),
    enabled,
  });
}

export function saveExpanded(key: string, ids: string[]) {
  return api.PUT('/v1/projects/{key}/docs/expanded', { params: { path: { key } }, body: { ids } });
}

/** Mutations refetch every wiki query of the project; the server's doc events do the same for other tabs. */
function useWikiMutation<V, R>(key: string, fn: (v: V) => Promise<R>) {
  const qc = useQueryClient();
  return useMutation({ mutationFn: fn, onSuccess: () => qc.invalidateQueries({ queryKey: docKeys.all(key) }) });
}

export function useCreateDoc(key: string) {
  return useWikiMutation(key, (body: Schemas['DocCreate']) =>
    call(api.POST('/v1/projects/{key}/docs', { params: { path: { key } }, body })));
}

export function useMoveDoc(key: string) {
  return useWikiMutation(key, ({ id, ...body }: Schemas['DocMove'] & { id: string }) =>
    call(api.POST('/v1/projects/{key}/docs/{doc}/move', { params: { path: { key, doc: id } }, body })));
}

export function useUpdateDoc(key: string) {
  return useWikiMutation(key, ({ id, ...body }: Schemas['DocUpdate'] & { id: string }) =>
    call(api.PATCH('/v1/projects/{key}/docs/{doc}', { params: { path: { key, doc: id }, header: {} }, body })));
}

export const TYPE_LABEL: Record<DocType, string> = {
  pillar: 'Pillar', strategy: 'Strategy', tactic: 'Tactic', plan: 'Plan', cycle: 'Cycle', subdoc: 'Cycle sub-doc', free: 'Free doc',
};

/** The type a new doc gets under this parent (FR-2.2 table); null when only the cycle's own buttons add children. */
export function childType(parent: DocNode | { type: 'root-chain' } | { type: 'root-free' }): DocType | null {
  switch (parent.type) {
    case 'root-chain': return 'pillar';
    case 'root-free': return 'free';
    case 'pillar': return 'strategy';
    case 'strategy': return 'tactic';
    case 'tactic': return 'plan';
    case 'plan': return 'cycle';
    case 'free': return 'free';
    default: return null;
  }
}

export function useRatifyDoc(key: string) {
  return useWikiMutation(key, ({ id, version }: { id: string; version: number }) =>
    call(api.POST('/v1/projects/{key}/docs/{doc}/ratify', { params: { path: { key, doc: id }, header: { 'If-Match': `"${version}"` } } })));
}

export function useNewDaily(key: string) {
  return useWikiMutation(key, (cycleId: string) =>
    call(api.POST('/v1/projects/{key}/docs/{doc}/dailies', { params: { path: { key, doc: cycleId } } })));
}

export type DocTemplate = Schemas['DocTemplate'];

export const templateKeys = (key: string) => [key, 'templates'] as const;

export function useTemplates(key: string) {
  return useQuery({
    queryKey: templateKeys(key),
    queryFn: () => call(api.GET('/v1/projects/{key}/templates', { params: { path: { key } } })).then((d) => d.items),
  });
}

export function useSaveTemplate(key: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: ({ id, markdown }: { id: string; markdown: string }) =>
      call(api.PUT('/v1/projects/{key}/templates/{template}', { params: { path: { key, template: id } }, body: { markdown } })),
    onSuccess: () => qc.invalidateQueries({ queryKey: templateKeys(key) }),
  });
}

export function useResetTemplate(key: string) {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (id: string) => call(api.DELETE('/v1/projects/{key}/templates/{template}', { params: { path: { key, template: id } } })),
    onSuccess: () => qc.invalidateQueries({ queryKey: templateKeys(key) }),
  });
}
