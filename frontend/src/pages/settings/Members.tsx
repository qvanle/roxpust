import { useState } from 'react';
import { useNavigate } from 'react-router';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { useMe } from '../../app/me';
import { canManage, formatDate, ROLE_LABEL, type Project, type Role } from '../../app/projects';
import { Avatar } from '../../components/Avatar';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Pill } from '../../components/Pill';
import { Table } from '../../components/Table';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import s from '../Pages.module.css';

type Member = Schemas['Member'];
type Invite = Schemas['Invite'];
const ROLES: Role[] = ['owner', 'admin', 'member', 'guest'];

/** Which roles I may hand out or take away: Owners all, Admins all but Owner (FR-1.5 role matrix). */
function mayManage(mine: Role | null | undefined, theirs: Role): boolean {
  if (mine === 'owner') return true;
  if (mine === 'admin') return theirs !== 'owner';
  return false;
}

/** Settings → Members: everyone sees the list (FR-1.5.7); Owners and Admins change it (FR-1.5.1 to FR-1.5.4). */
export function Members({ project }: { project: Project }) {
  const key = project.key;
  const me = useMe();
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const [adding, setAdding] = useState(false);
  const active = project.state === 'active';
  const manage = canManage(project.role) && active;

  const members = useQuery({
    queryKey: [key, 'member'],
    queryFn: () => call(api.GET('/v1/projects/{key}/members', { params: { path: { key } } })).then((d) => d.items),
  });
  const invites = useQuery({
    queryKey: [key, 'member', 'invites'],
    queryFn: () => call(api.GET('/v1/projects/{key}/invites', { params: { path: { key } } })).then((d) => d.items),
    enabled: canManage(project.role),
  });
  const refresh = () => qc.invalidateQueries({ queryKey: [key, 'member'] });

  const changeRole = useMutation({
    mutationFn: ({ userId, role }: { userId: string; role: Role }) =>
      call(api.PATCH('/v1/projects/{key}/members/{userId}', { params: { path: { key, userId } }, body: { role } })),
    onSuccess: () => { refresh(); toast('Role changed'); },
    onError: (e) => { refresh(); toast(message(e), 'error'); },
  });
  const remove = useMutation({
    mutationFn: (userId: string) => call(api.DELETE('/v1/projects/{key}/members/{userId}', { params: { path: { key, userId } } })),
    onSuccess: async (_, userId) => {
      if (userId === me.data?.id) {
        // wait for the project list to refetch, or home opens the project just left from the cache (AC-1.5.4)
        await qc.invalidateQueries({ queryKey: ['projects'] });
        toast(`You left ${project.name}`);
        navigate('/');
      } else {
        refresh();
        toast('Removed');
      }
    },
    onError: (e) => toast(message(e), 'error'),
  });
  const cancelInvite = useMutation({
    mutationFn: (inviteId: string) => call(api.DELETE('/v1/projects/{key}/invites/{inviteId}', { params: { path: { key, inviteId } } })),
    onSuccess: () => { refresh(); toast('Invite cancelled'); },
    onError: (e) => toast(message(e), 'error'),
  });

  const myId = me.data?.id;
  return (
    <div className={f.section}>
      <div className={s.actions}>
        <span className={s.grow} />
        {project.role && active && <Button onClick={() => remove.mutate(myId!)} disabled={!myId}>Leave project</Button>}
        {manage && <Button variant="primary" onClick={() => setAdding(true)}>Add people</Button>}
      </div>
      <Table<Member> caption="Members" rows={members.data ?? []} rowKey={(m) => m.user.id} columns={[
        { key: 'name', header: 'Name', cell: (m) => (
          <span className={s.actions}>
            <Avatar name={m.user.displayName} src={m.user.avatarUrl} size="sm" />
            {m.user.displayName}
            {m.user.deactivated && <Pill tone="grey">Deactivated</Pill>}
          </span>
        ) },
        { key: 'handle', header: 'Handle', cell: (m) => `@${m.user.handle}` },
        { key: 'role', header: 'Role', cell: (m) => manage && m.user.id !== myId && mayManage(project.role, m.role) ? (
          <select className={f.select} aria-label={`Role of ${m.user.displayName}`} value={m.role}
            onChange={(e) => changeRole.mutate({ userId: m.user.id, role: e.target.value as Role })}>
            {ROLES.filter((r) => mayManage(project.role, r)).map((r) => <option key={r} value={r}>{ROLE_LABEL[r]}</option>)}
          </select>
        ) : ROLE_LABEL[m.role] },
        { key: 'added', header: 'Added', cell: (m) => formatDate(m.addedAt) },
        { key: 'by', header: 'Added by', cell: (m) => (m.addedBy ? `@${m.addedBy.handle}` : '—') },
        { key: 'actions', header: '', cell: (m) => manage && m.user.id !== myId && mayManage(project.role, m.role) ? (
          <Button size="sm" variant="ghost" onClick={() => remove.mutate(m.user.id)}>Remove</Button>
        ) : null },
      ]} />

      {canManage(project.role) && (
        <>
          <h2 className={f.h2}>Invites</h2>
          <Table<Invite> caption="Pending invites" rows={invites.data ?? []} rowKey={(i) => i.id} empty="No pending invites" columns={[
            { key: 'email', header: 'Email', cell: (i) => i.email },
            { key: 'role', header: 'Role', cell: (i) => ROLE_LABEL[i.role] },
            { key: 'status', header: 'Status', cell: (i) => i.status === 'expired' ? <Pill tone="red">Expired</Pill> : <Pill tone="amber">Pending</Pill> },
            { key: 'expires', header: 'Expires', cell: (i) => formatDate(i.expiresAt) },
            { key: 'actions', header: '', cell: (i) => manage ? <Button size="sm" variant="ghost" onClick={() => cancelInvite.mutate(i.id)}>Cancel</Button> : null },
          ]} />
        </>
      )}
      <AddPeople open={adding} onClose={() => setAdding(false)} project={project} onDone={refresh} />
    </div>
  );
}

function AddPeople({ open, onClose, project, onDone }: { open: boolean; onClose: () => void; project: Project; onDone: () => void }) {
  const [who, setWho] = useState('');
  const [role, setRole] = useState<Role>('member');
  const [error, setError] = useState<string | null>(null);
  const toast = useToast();
  const add = useMutation({
    mutationFn: () => {
      const v = who.trim().replace(/^@/, '');
      const body = v.includes('@') ? { email: v, role } : { handle: v, role };
      return call(api.POST('/v1/projects/{key}/members', { params: { path: { key: project.key } }, body }));
    },
    onSuccess: (r) => {
      onDone();
      toast(r.member ? `Added ${r.member.user.displayName}` : `Invited ${r.invite?.email}; the invite lasts 14 days`);
      close();
    },
    onError: (e) => setError(message(e)),
  });
  const close = () => {
    setWho('');
    setRole('member');
    setError(null);
    onClose();
  };
  return (
    <Dialog open={open} title={`Add people to ${project.name}`} onClose={close} footer={<>
      <Button onClick={close}>Cancel</Button>
      <Button variant="primary" type="submit" form="add-people" disabled={!who.trim() || add.isPending}>Add</Button>
    </>}>
      <form id="add-people" onSubmit={(e) => { e.preventDefault(); setError(null); add.mutate(); }} noValidate>
        <div className={f.field}>
          <label className={f.label} htmlFor="ap-who">Handle or email</label>
          <input id="ap-who" className={f.input} value={who} onChange={(e) => setWho(e.target.value)} autoComplete="off" />
          <span className={f.hint}>Someone without an account gets an invite; it becomes membership when they first sign in.</span>
        </div>
        <div className={f.field} style={{ marginTop: 12 }}>
          <label className={f.label} htmlFor="ap-role">Role</label>
          <select id="ap-role" className={f.select} value={role} onChange={(e) => setRole(e.target.value as Role)}>
            {ROLES.filter((r) => mayManage(project.role, r)).map((r) => <option key={r} value={r}>{ROLE_LABEL[r]}</option>)}
          </select>
        </div>
        {error && <p role="alert" className={f.error} style={{ marginTop: 12 }}>{error}</p>}
      </form>
    </Dialog>
  );
}
