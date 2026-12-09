import { Link, NavLink, Navigate, Route, Routes } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { call, message, type Schemas } from '../api/call';
import { useMe } from '../app/me';
import { formatDate } from '../app/projects';
import { Pill } from '../components/Pill';
import { Table } from '../components/Table';
import { useToast } from '../components/Toast';
import s from './Pages.module.css';

/** Site admin pages (FR-1.3, FR-1.5 matrix rows "list every project" and "make a site admin or disable a user"). */
export function Admin() {
  const me = useMe();
  if (!me.data) return null;
  if (!me.data.siteAdmin) {
    return (
      <section className={s.page} aria-labelledby="h">
        <h1 id="h" className={s.title}>Not allowed</h1>
        <p className={s.muted}>Only site admins can open this page.</p>
      </section>
    );
  }
  return (
    <section className={`${s.page} ${s.wide}`} aria-labelledby="h">
      <h1 id="h" className={s.title}>Admin</h1>
      <nav aria-label="Admin sections" className={s.subnav}>
        <NavLink to="/admin/users" className={({ isActive }) => (isActive ? s.on : undefined)}>Users</NavLink>
        <NavLink to="/admin/projects" className={({ isActive }) => (isActive ? s.on : undefined)}>Projects</NavLink>
      </nav>
      <Routes>
        <Route index element={<Navigate to="users" replace />} />
        <Route path="users" element={<Users myId={me.data.id} />} />
        <Route path="projects" element={<Projects />} />
      </Routes>
    </section>
  );
}

function Users({ myId }: { myId: string }) {
  const qc = useQueryClient();
  const toast = useToast();
  const users = useQuery({ queryKey: ['admin', 'users'], queryFn: () => call(api.GET('/v1/admin/users')).then((d) => d.items) });
  const update = useMutation({
    mutationFn: ({ userId, body }: { userId: string; body: Schemas['AdminUserUpdate'] }) =>
      call(api.PATCH('/v1/admin/users/{userId}', { params: { path: { userId } }, body })),
    onMutate: async ({ userId, body }) => {
      await qc.cancelQueries({ queryKey: ['admin', 'users'] });
      const before = qc.getQueryData<Schemas['AdminUser'][]>(['admin', 'users']);
      qc.setQueryData<Schemas['AdminUser'][]>(['admin', 'users'], (rows) => rows?.map((u) => (u.id === userId ? { ...u, ...body } : u)));
      return { before };
    },
    onSuccess: () => toast('Saved'),
    onError: (e, _vars, ctx) => {
      if (ctx?.before) qc.setQueryData(['admin', 'users'], ctx.before);
      toast(message(e), 'error');
    },
    onSettled: () => qc.invalidateQueries({ queryKey: ['admin', 'users'] }),
  });
  return (
    <Table<Schemas['AdminUser']> caption="Users" rows={users.data ?? []} rowKey={(u) => u.id} columns={[
      { key: 'name', header: 'Name', cell: (u) => <>{u.displayName} {u.disabled && <Pill tone="grey">Disabled</Pill>}</> },
      { key: 'handle', header: 'Handle', cell: (u) => `@${u.handle}` },
      { key: 'email', header: 'Email', cell: (u) => u.email ?? '—' },
      { key: 'login', header: 'Last sign-in', cell: (u) => formatDate(u.lastLoginAt, true) },
      { key: 'admin', header: 'Site admin', cell: (u) => (
        <input type="checkbox" aria-label={`Site admin: ${u.displayName}`} checked={u.siteAdmin}
          onChange={(e) => update.mutate({ userId: u.id, body: { siteAdmin: e.target.checked } })} />
      ) },
      { key: 'disabled', header: 'Disabled', cell: (u) => (
        <input type="checkbox" aria-label={`Disabled: ${u.displayName}`} checked={u.disabled} disabled={u.id === myId}
          onChange={(e) => update.mutate({ userId: u.id, body: { disabled: e.target.checked } })} />
      ) },
    ]} />
  );
}

function Projects() {
  const projects = useQuery({ queryKey: ['admin', 'projects'], queryFn: () => call(api.GET('/v1/admin/projects')).then((d) => d.items) });
  return (
    <Table<Schemas['AdminProject']> caption="Every project" rows={projects.data ?? []} rowKey={(p) => p.key} columns={[
      { key: 'name', header: 'Name', cell: (p) => <Link to={`/${p.key}`}>{p.name}</Link> },
      { key: 'key', header: 'Key', cell: (p) => <span className={s.mono}>{p.key}</span> },
      { key: 'state', header: 'State', cell: (p) => (p.state === 'active' ? 'Active' : p.state === 'archived' ? 'Archived' : 'Pending deletion') },
      { key: 'members', header: 'Members', cell: (p) => String(p.members) },
      { key: 'created', header: 'Created', cell: (p) => formatDate(p.createdAt) },
    ]} />
  );
}
