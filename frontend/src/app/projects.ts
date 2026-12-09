import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { call, type Schemas } from '../api/call';

export type Role = Schemas['Role'];
export type Project = Schemas['Project'];
export type ProjectSummary = Schemas['ProjectSummary'];

/** Every project I am in, archived included; the switcher groups them (FR-1.4.8, FR-1.4.10). */
export function useMyProjects() {
  return useQuery({
    queryKey: ['projects'],
    queryFn: () => call(api.GET('/v1/projects', { params: { query: { archived: true } } })).then((d) => d.items),
    staleTime: 30_000,
  });
}

export function useProject(key: string | undefined) {
  return useQuery({
    queryKey: [key, 'project'],
    queryFn: () => call(api.GET('/v1/projects/{key}', { params: { path: { key: key! } } })),
    enabled: !!key,
    retry: false,
  });
}

export function useCreateProject() {
  const qc = useQueryClient();
  return useMutation({
    mutationFn: (body: Schemas['ProjectCreate']) => call(api.POST('/v1/projects', { body })),
    onSuccess: () => qc.invalidateQueries({ queryKey: ['projects'] }),
  });
}

/** Remembers the tab I was on, so <base>/<key> reopens it (FR-1.4.4) and the switcher orders by visit. */
export async function rememberVisit(key: string, lastTab: Schemas['ProjectPrefs']['lastTab']) {
  await api.PUT('/v1/me/prefs/{key}', { params: { path: { key } }, body: { lastTab } });
}

export const canManage = (role: Role | null | undefined) => role === 'owner' || role === 'admin';
/** Members and up write content; Guests only read (F5). */
export const canWrite = (role: Role | null | undefined) => canManage(role) || role === 'member';

export const ROLE_LABEL: Record<Role, string> = { owner: 'Owner', admin: 'Admin', member: 'Member', guest: 'Guest' };

/** A key suggestion from a name: lowercase letters, digits and hyphens, starting with a letter (FR-1.4.2). */
export function suggestKey(name: string): string {
  const k = name.toLowerCase().normalize('NFKD').replace(/[^a-z0-9]+/g, '-').replace(/^[^a-z]+/, '').replace(/-+$/, '');
  return k.slice(0, 32).replace(/-+$/, '');
}

/** The rules the server checks, so the dialog can say which one is broken before sending (FR-1.4.2). */
export function keyProblem(key: string): string | null {
  if (key.length < 2 || key.length > 32) return 'A key is 2 to 32 characters';
  if (key !== key.toLowerCase()) return 'Use lowercase letters';
  if (!/^[a-z0-9-]+$/.test(key)) return 'Use only letters, digits and hyphens';
  if (!/^[a-z]/.test(key)) return 'Start with a letter';
  return null;
}

export function formatDate(iso: string | null | undefined, withTime = false): string {
  if (!iso) return '—';
  const d = new Date(iso);
  return withTime
    ? d.toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' })
    : d.toLocaleDateString(undefined, { dateStyle: 'medium' });
}
