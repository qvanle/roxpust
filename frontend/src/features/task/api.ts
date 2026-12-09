import { keepPreviousData, useInfiniteQuery, useMutation, useQuery } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, type Schemas } from '../../api/call';

export type Story = Schemas['Story'];
export type StoryStatus = Schemas['StoryStatus'];
export type StoryPriority = Schemas['StoryPriority'];
export type Label = Schemas['Label'];

export const STATUSES: StoryStatus[] = ['idea', 'refining', 'ready', 'specifying', 'implementing', 'review', 'done'];
export const STATUS_LABEL: Record<StoryStatus, string> = {
  idea: 'Idea', refining: 'Refining', ready: 'Ready', specifying: 'Specifying', implementing: 'Implementing', review: 'Review', done: 'Done',
};
export const PRIORITIES: StoryPriority[] = ['urgent', 'high', 'medium', 'low'];

/**
 * Task queries live under [key, 'story', …], so any story.* event on the project's stream refetches them
 * (app/events.ts): boards, lists and drawers stay current without a reload (FR-3.4.13, FR-3.6.2).
 */
export const storyKeys = {
  all: (key: string) => [key, 'story'] as const,
  one: (key: string, ref: string) => [key, 'story', 'one', ref] as const,
  list: (key: string, q: StoryQuery) => [key, 'story', 'list', q] as const,
  labels: (key: string) => [key, 'story', 'labels'] as const,
};

export type StoryQuery = {
  sprint?: string; status?: StoryStatus[]; priority?: StoryPriority[]; label?: string[]; assignee?: string[]; tactic?: string[];
  q?: string; filter?: string;
};

export function getStory(key: string, story: string): Promise<Story> {
  return call(api.GET('/v1/projects/{key}/stories/{story}', { params: { path: { key, story } } }));
}

export function useStory(key: string, ref: string | undefined) {
  return useQuery({ queryKey: storyKeys.one(key, ref ?? ''), queryFn: () => getStory(key, ref!), enabled: !!ref, retry: false });
}

/** Every page of a list, in rank order: a sprint has at most a few hundred stories (FR-3.N.1). */
export async function listAll(key: string, q: StoryQuery): Promise<Story[]> {
  const out: Story[] = [];
  let cursor: string | undefined;
  do {
    const page = await call(api.GET('/v1/projects/{key}/stories', { params: { path: { key }, query: { ...q, limit: 200, cursor } } }));
    out.push(...page.items);
    cursor = page.nextCursor ?? undefined;
  } while (cursor);
  return out;
}

/**
 * A long list (the backlog) a page of 200 at a time, shown as soon as the first page is in; the rest load as the
 * reader scrolls (AC-3.N.1: 20,000 stories).
 */
export function useStoryPages(key: string, q: StoryQuery) {
  return useInfiniteQuery({
    queryKey: [...storyKeys.list(key, q), 'pages'] as const,
    queryFn: ({ pageParam }) => call(api.GET('/v1/projects/{key}/stories', { params: { path: { key }, query: { ...q, limit: 200, cursor: pageParam } } })),
    initialPageParam: undefined as string | undefined,
    getNextPageParam: (last) => last.nextCursor ?? undefined,
    placeholderData: keepPreviousData,
  });
}

export function useStories(key: string, q: StoryQuery, enabled = true) {
  return useQuery({ queryKey: storyKeys.list(key, q), queryFn: () => listAll(key, q), enabled, placeholderData: keepPreviousData });
}

/** Stories for the @ picker: by ID (ALPHA-12) or words in the title. */
export function useStorySearch(key: string, text: string, enabled: boolean) {
  return useQuery({
    queryKey: [key, 'story', 'search', text] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/stories', { params: { path: { key }, query: { q: text, limit: 6 } } })).then((p) => p.items),
    enabled: enabled && text.trim().length > 0,
    staleTime: 5_000,
  });
}

export function useLabels(key: string) {
  return useQuery({
    queryKey: storyKeys.labels(key),
    queryFn: () => call(api.GET('/v1/projects/{key}/labels', { params: { path: { key } } })).then((l) => l.items),
    staleTime: 30_000,
  });
}

export type Sprint = Schemas['Sprint'];
export type SavedFilter = Schemas['SavedFilter'];
export type SavedFilterQuery = Schemas['SavedFilterQuery'];

/** Sprints come and go with their cycle docs, so they refetch on sprint.* and doc.* events alike. */
export function useSprints(key: string) {
  return useQuery({
    queryKey: [key, 'sprint', 'list'] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/sprints', { params: { path: { key } } })).then((d) => d.items),
    staleTime: 10_000,
  });
}

export const filterKeys = (key: string) => [key, 'story', 'filters'] as const;

export function useFilters(key: string) {
  return useQuery({
    queryKey: filterKeys(key),
    queryFn: () => call(api.GET('/v1/projects/{key}/filters', { params: { path: { key } } })).then((d) => d.items),
    staleTime: 10_000,
  });
}

export function useMembers(key: string) {
  return useQuery({
    queryKey: [key, 'member'],
    queryFn: () => call(api.GET('/v1/projects/{key}/members', { params: { path: { key } } })).then((d) => d.items),
    staleTime: 30_000,
  });
}

/** Where a story goes: a rank in its own list, or another list (a sprint, or null for the backlog). */
export type Placement =
  | { kind: 'rank'; before?: string; after?: string; to?: 'top' | 'bottom' }
  | { kind: 'plan'; sprintId: string | null; after?: string };

export function place(key: string, story: Story, p: Placement): Promise<Story> {
  const params = { path: { key, story: story.ref }, header: { 'If-Match': `"${story.version}"` } };
  return p.kind === 'rank'
    ? call(api.POST('/v1/projects/{key}/stories/{story}/rank', { params, body: { before: p.before, after: p.after, to: p.to } }))
    : call(api.POST('/v1/projects/{key}/stories/{story}/plan', { params, body: { sprintId: p.sprintId ?? undefined, after: p.after } }));
}

export function useCreateStory(key: string) {
  return useMutation({
    mutationFn: (body: Schemas['StoryCreate']) => call(api.POST('/v1/projects/{key}/stories', { params: { path: { key } }, body })),
  });
}

export const sprintKeys = {
  all: (key: string) => [key, 'sprint'] as const,
  one: (key: string, id: string) => [key, 'sprint', 'one', id] as const,
};

export function useSprint(key: string, id: string | undefined) {
  return useQuery({
    queryKey: sprintKeys.one(key, id ?? ''),
    queryFn: () => call(api.GET('/v1/projects/{key}/sprints/{sprint}', { params: { path: { key, sprint: id! } } })),
    enabled: !!id,
    retry: false,
  });
}

export function useBoardPrefs(key: string) {
  return useQuery({
    queryKey: [key, 'board-prefs'] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/board-prefs', { params: { path: { key } } })),
    staleTime: Infinity,
  });
}

export type MoveResult = Schemas['MoveResult'];

/** A status move: 200 when it applies, 202 when it waits for the gate owner (FR-3.2.4); If-Match quotes the version. */
export function moveStatus(key: string, story: Story, toStatus: StoryStatus, comment?: string): Promise<MoveResult> {
  return call(api.POST('/v1/projects/{key}/stories/{story}/move', {
    params: { path: { key, story: story.ref }, header: { 'If-Match': `"${story.version}"` } },
    body: { toStatus, comment },
  }));
}

/** Live stories counted by status and priority: the backlog (`none`), one sprint, or all (Task overview). */
export function useStorySummary(key: string, sprint?: string) {
  return useQuery({
    queryKey: [key, 'story', 'summary', sprint ?? 'all'] as const,
    queryFn: () => call(api.GET('/v1/projects/{key}/stories/summary', { params: { path: { key }, query: { sprint } } })),
  });
}

/** The project's story history, newest first (Task overview); story and approval events refetch it. */
export function useProjectActivity(key: string, limit = 10) {
  return useInfiniteQuery({
    queryKey: [key, 'story', 'activity-feed', limit] as const,
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) => call(api.GET('/v1/projects/{key}/activity', { params: { path: { key }, query: { limit, cursor: pageParam } } })),
    getNextPageParam: (p) => p.nextCursor ?? undefined,
  });
}

/** A plan's velocity: done stories in its last closed sprints, and their average (FR-3.5.4). */
export function useVelocity(key: string, plan?: string) {
  return useQuery({
    queryKey: [key, 'sprint', 'velocity', plan ?? ''] as const,
    enabled: !!plan,
    queryFn: () => call(api.GET('/v1/projects/{key}/plans/{plan}/velocity', { params: { path: { key, plan: plan! } } })),
  });
}
