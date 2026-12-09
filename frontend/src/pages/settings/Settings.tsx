import { useEffect, useState } from 'react';
import { NavLink, Navigate, Route, Routes, useNavigate, useParams } from 'react-router';
import { useInfiniteQuery, useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message, type Schemas } from '../../api/call';
import { canManage, formatDate, keyProblem, useProject, type Project } from '../../app/projects';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import { Pill } from '../../components/Pill';
import { Table } from '../../components/Table';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import s from '../Pages.module.css';
import { Members } from './Members';
import { TemplatesSettings } from '../../features/wiki/TemplatesSettings';

/** Settings → General, Members, Gates, Templates, Lifecycle, Audit (FR-1.4 to FR-1.6, FR-3.2.3). */
export function Settings() {
  const { key = '' } = useParams();
  const project = useProject(key);
  if (!project.data) return null;
  const p = project.data;
  const manage = canManage(p.role);
  const seesAudit = manage || p.siteAdminView;
  const sections = [
    { path: 'general', label: 'General' },
    { path: 'members', label: 'Members' },
    { path: 'gates', label: 'Gates' },
    { path: 'templates', label: 'Templates' },
    ...(p.role === 'owner' || p.role === 'admin' || p.siteAdminView ? [{ path: 'lifecycle', label: 'Lifecycle' }] : []),
    ...(seesAudit ? [{ path: 'audit', label: 'Audit' }] : []),
  ];
  return (
    <section className={`${s.page} ${s.wide}`} aria-labelledby="h">
      <h1 id="h" className={s.title}>Settings</h1>
      <nav aria-label="Settings sections" className={s.subnav}>
        {sections.map((x) => <NavLink key={x.path} to={`/${p.key}/settings/${x.path}`} className={({ isActive }) => (isActive ? s.on : undefined)}>{x.label}</NavLink>)}
      </nav>
      <Routes>
        <Route index element={<Navigate to="general" replace />} />
        <Route path="general" element={<General project={p} />} />
        <Route path="members" element={<Members project={p} />} />
        <Route path="gates" element={<Gates project={p} />} />
        <Route path="templates" element={<TemplatesSettings project={p} />} />
        <Route path="lifecycle" element={<Lifecycle project={p} />} />
        {seesAudit && <Route path="audit" element={<Audit project={p} />} />}
      </Routes>
    </section>
  );
}

const zones = (): string[] => {
  const intl = Intl as unknown as { supportedValuesOf?: (k: string) => string[] };
  return intl.supportedValuesOf ? intl.supportedValuesOf('timeZone') : ['UTC', 'Asia/Ho_Chi_Minh'];
};

export function TimeZoneSelect({ id, value, onChange, disabled }: { id: string; value: string; onChange: (v: string) => void; disabled?: boolean }) {
  const all = zones();
  return (
    <select id={id} className={f.select} value={value} onChange={(e) => onChange(e.target.value)} disabled={disabled}>
      {!all.includes(value) && value && <option value={value}>{value}</option>}
      {all.map((z) => <option key={z} value={z}>{z}</option>)}
    </select>
  );
}

function General({ project }: { project: Project }) {
  const [name, setName] = useState(project.name);
  const [key, setKey] = useState(project.key);
  const [tz, setTz] = useState(project.timeZone);
  const [error, setError] = useState<string | null>(null);
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const editable = canManage(project.role) && project.state === 'active';

  useEffect(() => {
    setName(project.name);
    setKey(project.key);
    setTz(project.timeZone);
  }, [project.name, project.key, project.timeZone]);

  const save = useMutation({
    mutationFn: () => call(api.PATCH('/v1/projects/{key}', {
      params: { path: { key: project.key }, header: { 'If-Match': `"${project.version}"` } },
      body: { name: name.trim(), key, timeZone: tz },
    })),
    onSuccess: (p) => {
      qc.setQueryData([p.key, 'project'], p);
      qc.invalidateQueries({ queryKey: ['projects'] });
      toast('Saved');
      if (p.key !== project.key) navigate(`/${p.key}/settings/general`, { replace: true });
    },
    onError: (e) => setError(message(e)),
  });

  const submit = (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    const problem = key !== project.key ? keyProblem(key) : null;
    if (problem) return setError(problem);
    save.mutate();
  };

  return (
    <form onSubmit={submit} className={f.section} noValidate>
      <div className={f.field}>
        <label className={f.label} htmlFor="g-name">Name</label>
        <input id="g-name" className={f.input} value={name} onChange={(e) => setName(e.target.value)} disabled={!editable} />
      </div>
      <div className={f.field}>
        <label className={f.label} htmlFor="g-key">Key</label>
        <input id="g-key" className={`${f.input} ${f.mono}`} value={key} onChange={(e) => setKey(e.target.value)} disabled={!editable} />
        <span className={f.hint}>Old links keep working. The old key stays reserved for this project for 90 days.</span>
      </div>
      <div className={f.field}>
        <label className={f.label} htmlFor="g-tz">Time zone</label>
        <TimeZoneSelect id="g-tz" value={tz} onChange={setTz} disabled={!editable} />
      </div>
      {error && <p role="alert" className={f.error}>{error}</p>}
      {editable && <div><Button variant="primary" type="submit" disabled={save.isPending}>Save</Button></div>}
    </form>
  );
}

function useMembers(key: string) {
  return useQuery({
    queryKey: [key, 'member'],
    queryFn: () => call(api.GET('/v1/projects/{key}/members', { params: { path: { key } } })).then((d) => d.items),
  });
}

function Gates({ project }: { project: Project }) {
  const gates = useQuery({
    queryKey: [project.key, 'project', 'gates'],
    queryFn: () => call(api.GET('/v1/projects/{key}/gates', { params: { path: { key: project.key } } })).then((d) => d.items),
  });
  const members = useMembers(project.key);
  const qc = useQueryClient();
  const toast = useToast();
  const editable = canManage(project.role) && project.state === 'active';
  const set = useMutation({
    mutationFn: ({ gateNo, owner }: { gateNo: number; owner: string | null }) =>
      call(api.PUT('/v1/projects/{key}/gates/{gateNo}', { params: { path: { key: project.key, gateNo } }, body: { ownerUserId: owner ?? undefined } })),
    onSuccess: () => qc.invalidateQueries({ queryKey: [project.key, 'project', 'gates'] }),
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <div className={f.section}>
      <p className={s.muted}>Each gate (0 to 6) has one owner, who must be a member of the project.</p>
      {(gates.data ?? []).filter((g) => g.gateNo >= 2 && !g.owner).map((g) => (
        <p key={g.gateNo} role="alert" className={s.warning}>Gate {g.gateNo} has no owner: Owners and Admins approve its moves until one is set.</p>
      ))}
      <Table<Schemas['Gate']> caption="Gate owners" rows={gates.data ?? []} rowKey={(g) => String(g.gateNo)} columns={[
        { key: 'gate', header: 'Gate', cell: (g) => `Gate ${g.gateNo}` },
        { key: 'owner', header: 'Owner', cell: (g) => editable ? (
          <select className={f.select} aria-label={`Owner of gate ${g.gateNo}`} value={g.owner?.id ?? ''}
            onChange={(e) => set.mutate({ gateNo: g.gateNo, owner: e.target.value || null })}>
            <option value="">No owner</option>
            {(members.data ?? []).map((m) => <option key={m.user.id} value={m.user.id}>{m.user.displayName} (@{m.user.handle})</option>)}
          </select>
        ) : (g.owner ? `${g.owner.displayName} (@${g.owner.handle})` : 'No owner') },
      ]} />
    </div>
  );
}

function Lifecycle({ project }: { project: Project }) {
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const [confirming, setConfirming] = useState(false);
  const [typed, setTyped] = useState('');
  const [error, setError] = useState<string | null>(null);
  const owner = project.role === 'owner' || project.siteAdminView;
  const path = { params: { path: { key: project.key } } };
  const done = (p: Project, text: string) => {
    qc.setQueryData([p.key, 'project'], p);
    qc.invalidateQueries({ queryKey: ['projects'] });
    toast(text);
  };
  const archive = useMutation({ mutationFn: () => call(api.POST('/v1/projects/{key}/archive', path)), onSuccess: (p) => done(p, 'Archived'), onError: (e) => toast(message(e), 'error') });
  const restore = useMutation({ mutationFn: () => call(api.POST('/v1/projects/{key}/restore', path)), onSuccess: (p) => done(p, 'Restored'), onError: (e) => toast(message(e), 'error') });
  const cancel = useMutation({ mutationFn: () => call(api.POST('/v1/projects/{key}/cancel-deletion', path)), onSuccess: (p) => done(p, 'Deletion cancelled'), onError: (e) => toast(message(e), 'error') });
  const del = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/delete', { ...path, body: { confirmKey: typed } })),
    onSuccess: (p) => {
      setConfirming(false);
      done(p, 'Set for deletion');
      if (!owner) navigate('/');
    },
    onError: (e) => setError(message(e)),
  });

  return (
    <div className={f.section}>
      <p>State: <Pill tone={project.state === 'active' ? 'green' : project.state === 'archived' ? 'grey' : 'red'}>
        {project.state === 'active' ? 'Active' : project.state === 'archived' ? 'Archived' : 'Pending deletion'}</Pill></p>
      {project.state === 'active' && (
        <div className={f.section}>
          <h2 className={f.h2}>Archive</h2>
          <p className={s.muted}>Everyone keeps read access; nothing can change until it is restored.</p>
          <div><Button onClick={() => archive.mutate()} disabled={archive.isPending}>Archive project</Button></div>
        </div>
      )}
      {project.state === 'archived' && (
        <>
          <div className={f.section}>
            <h2 className={f.h2}>Restore</h2>
            <div><Button onClick={() => restore.mutate()} disabled={restore.isPending}>Restore project</Button></div>
          </div>
          {owner && (
            <div className={f.section}>
              <h2 className={f.h2}>Delete</h2>
              <p className={s.muted}>The project is hidden at once and erased after 7 days; until then an Owner can cancel.</p>
              <div><Button variant="danger" onClick={() => { setTyped(''); setError(null); setConfirming(true); }}>Delete project</Button></div>
            </div>
          )}
        </>
      )}
      {project.state === 'deletion_pending' && (
        <div className={f.section}>
          <p>It will be erased on <strong>{formatDate(project.purgeAt, true)}</strong>.</p>
          <div><Button onClick={() => cancel.mutate()} disabled={cancel.isPending}>Cancel deletion</Button></div>
        </div>
      )}
      <Dialog open={confirming} title={`Delete ${project.name}?`} onClose={() => setConfirming(false)} footer={<>
        <Button onClick={() => setConfirming(false)}>Cancel</Button>
        <Button variant="danger" onClick={() => del.mutate()} disabled={typed !== project.key || del.isPending}>Delete project</Button>
      </>}>
        <p>Type the project key <strong className={f.mono}>{project.key}</strong> to confirm.</p>
        <input className={`${f.input} ${f.mono}`} aria-label="Project key" value={typed} onChange={(e) => setTyped(e.target.value)} autoComplete="off" />
        {error && <p role="alert" className={f.error}>{error}</p>}
      </Dialog>
    </div>
  );
}

function Audit({ project }: { project: Project }) {
  const log = useInfiniteQuery({
    queryKey: [project.key, 'project', 'audit'],
    initialPageParam: undefined as string | undefined,
    queryFn: ({ pageParam }) => call(api.GET('/v1/projects/{key}/audit', { params: { path: { key: project.key }, query: { limit: 50, cursor: pageParam } } })),
    getNextPageParam: (last) => last.nextCursor ?? undefined,
  });
  const rows = log.data?.pages.flatMap((p) => p.items) ?? [];
  return (
    <div className={f.section}>
      <Table<Schemas['AuditEntry']> caption="Audit log" rows={rows} rowKey={(r) => String(r.id)} empty="No entries yet" columns={[
        { key: 'at', header: 'When', cell: (r) => formatDate(r.at, true) },
        { key: 'who', header: 'Who', cell: (r) => (
          <>{r.actor ? `@${r.actor.handle}` : r.actorType === 'bootstrap' ? 'bootstrap admin' : r.actorType}
            {r.viaToken && <span className={s.muted}> via token {r.viaToken}</span>}</>
        ) },
        { key: 'action', header: 'Action', cell: (r) => <span className={f.mono}>{r.action}</span> },
        { key: 'target', header: 'Target', cell: (r) => r.targetType ? `${r.targetType} ${r.targetId ?? ''}` : '—' },
        { key: 'ip', header: 'Source IP', cell: (r) => r.sourceIp ?? '—' },
      ]} />
      {log.hasNextPage && <div><Button onClick={() => log.fetchNextPage()} disabled={log.isFetchingNextPage}>Load older entries</Button></div>}
    </div>
  );
}
