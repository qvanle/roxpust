import { Link, NavLink, Navigate, Route, Routes } from 'react-router';
import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { call, message, type Schemas } from '../api/call';
import { useMe } from '../app/me';
import { formatDate } from '../app/projects';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { Pill } from '../components/Pill';
import f from '../components/Form.module.css';
import { Table } from '../components/Table';
import { useToast } from '../components/Toast';
import s from './Pages.module.css';

/** Site admin pages: list every project; invite people, reset passwords, make a site admin or disable a user. */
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
  const [link, setLink] = useState<{ title: string; url: string; expiresAt: string } | null>(null);
  const [inviting, setInviting] = useState(false);
  const reset = useMutation({
    mutationFn: (u: Schemas['AdminUser']) =>
      call(api.POST('/v1/admin/users/{userId}/password-reset', { params: { path: { userId: u.id } } })).then((r) => ({ ...r, who: u.displayName })),
    onSuccess: (r) => setLink({ title: `Password reset for ${r.who}`, url: r.url, expiresAt: r.expiresAt }),
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <>
    <div className={s.actions}>
      <span className={s.grow} />
      <Button variant="primary" onClick={() => setInviting(true)}>Invite someone</Button>
    </div>
    <Invite open={inviting} onClose={() => setInviting(false)} onLink={(l) => { setInviting(false); setLink(l); }} />
    {link && <LinkDialog {...link} onClose={() => setLink(null)} />}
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
      { key: 'reset', header: '', cell: (u) => (u.password
        ? <Button size="sm" variant="ghost" onClick={() => reset.mutate(u)} disabled={reset.isPending}>Reset password</Button>
        : null) },
    ]} />
    </>
  );
}

/** An email in, a one-time link out: the person opens it to name themselves and pick a password. */
function Invite({ open, onClose, onLink }: { open: boolean; onClose: () => void; onLink: (l: { title: string; url: string; expiresAt: string }) => void }) {
  const qc = useQueryClient();
  const [email, setEmail] = useState('');
  const [error, setError] = useState<string | null>(null);
  const invite = useMutation({
    mutationFn: () => call(api.POST('/v1/admin/invites', { body: { email: email.trim() } })),
    onSuccess: (r) => {
      setEmail('');
      qc.invalidateQueries({ queryKey: ['admin', 'users'] });
      onLink({ title: 'Invite link', url: r.url, expiresAt: r.expiresAt });
    },
    onError: (e) => setError(message(e)),
  });
  const close = () => { setEmail(''); setError(null); onClose(); };
  return (
    <Dialog open={open} title="Invite someone" onClose={close} footer={<>
      <Button onClick={close}>Cancel</Button>
      <Button variant="primary" type="submit" form="invite" disabled={!email.trim() || invite.isPending}>Make invite link</Button>
    </>}>
      <form id="invite" onSubmit={(e) => { e.preventDefault(); setError(null); invite.mutate(); }} noValidate>
        <div className={f.field}>
          <label className={f.label} htmlFor="inv-email">Email</label>
          <input id="inv-email" type="email" className={f.input} value={email} onChange={(e) => setEmail(e.target.value)} autoComplete="off" />
          <span className={f.hint}>Roxpust sends no email: you get a link to pass on. Project invites waiting for this email are accepted with the account.</span>
        </div>
        {error && <p role="alert" className={f.error}>{error}</p>}
      </form>
    </Dialog>
  );
}

function LinkDialog({ title, url, expiresAt, onClose }: { title: string; url: string; expiresAt: string; onClose: () => void }) {
  const [copied, setCopied] = useState(false);
  const copy = async () => {
    await navigator.clipboard?.writeText(url);
    setCopied(true);
  };
  return (
    <Dialog open title={title} onClose={onClose} footer={<Button variant="primary" onClick={onClose}>Done</Button>}>
      <p>Send this link to the person. It works once, until {formatDate(expiresAt, true)}. Anyone holding it can use it.</p>
      <div className={f.secret} data-testid="sign-in-link">{url}</div>
      <div><Button onClick={copy}>{copied ? 'Copied' : 'Copy'}</Button></div>
    </Dialog>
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
