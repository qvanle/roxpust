import { useEffect, useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { api } from '../api/client';
import { call, message, type Schemas } from '../api/call';
import { useMe } from '../app/me';
import { formatDate, useMyProjects } from '../app/projects';
import { useTheme, type Theme } from '../app/theme';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import { Pill } from '../components/Pill';
import { Table } from '../components/Table';
import { useToast } from '../components/Toast';
import f from '../components/Form.module.css';
import s from './Pages.module.css';
import { TimeZoneSelect } from './settings/Settings';

type Token = Schemas['Token'];

/** Profile: handle, theme, time zone; the password of a password account; sign out everywhere; personal API tokens. */
export function Profile() {
  const me = useMe();
  if (!me.data) return null;
  if (me.data.bootstrap) {
    return (
      <section className={s.page} aria-labelledby="h">
        <h1 id="h" className={s.title}>Profile</h1>
        <p className={s.muted}>The bootstrap admin has no profile or API tokens.</p>
      </section>
    );
  }
  return (
    <section className={`${s.page} ${s.wide}`} aria-labelledby="h">
      <h1 id="h" className={s.title}>Profile</h1>
      <ProfileForm me={me.data} />
      {me.data.password && <ChangePassword />}
      <Tokens />
      <SignOutEverywhere />
    </section>
  );
}

function ProfileForm({ me }: { me: Schemas['Me'] }) {
  const [handle, setHandle] = useState(me.handle);
  const [theme, setThemeValue] = useState<Theme>(me.theme ?? 'system');
  const [tz, setTz] = useState(me.timeZone ?? Intl.DateTimeFormat().resolvedOptions().timeZone);
  const [error, setError] = useState<string | null>(null);
  const qc = useQueryClient();
  const toast = useToast();
  const { setTheme } = useTheme();

  useEffect(() => setHandle(me.handle), [me.handle]);

  const save = useMutation({
    mutationFn: () => call(api.PATCH('/v1/me', { body: { handle: handle.trim(), theme, timeZone: tz } })),
    onSuccess: () => {
      setTheme(theme);
      qc.invalidateQueries({ queryKey: ['me'] });
      toast('Profile saved');
    },
    onError: (e) => setError(message(e)),
  });

  return (
    <form className={f.section} onSubmit={(e) => { e.preventDefault(); setError(null); save.mutate(); }} noValidate>
      {!me.password && <p className={s.muted}>Your name, email and picture come from sign-in and update each time you sign in.</p>}
      <div className={f.field}>
        <label className={f.label} htmlFor="pf-handle">Handle</label>
        <input id="pf-handle" className={f.input} value={handle} onChange={(e) => setHandle(e.target.value)} autoComplete="off" />
        <span className={f.hint}>Used for @mentions. 2 to 32 lowercase letters, digits, dots, hyphens or underscores.</span>
      </div>
      <div className={f.field}>
        <label className={f.label} htmlFor="pf-theme">Theme</label>
        <select id="pf-theme" className={f.select} value={theme} onChange={(e) => setThemeValue(e.target.value as Theme)}>
          <option value="system">Match my system</option>
          <option value="light">Light</option>
          <option value="dark">Dark</option>
        </select>
      </div>
      <div className={f.field}>
        <label className={f.label} htmlFor="pf-tz">Time zone</label>
        <TimeZoneSelect id="pf-tz" value={tz} onChange={setTz} />
      </div>
      {error && <p role="alert" className={f.error}>{error}</p>}
      <div><Button variant="primary" type="submit" disabled={save.isPending}>Save profile</Button></div>
    </form>
  );
}

function Tokens() {
  const qc = useQueryClient();
  const toast = useToast();
  const [creating, setCreating] = useState(false);
  const tokens = useQuery({ queryKey: ['tokens'], queryFn: () => call(api.GET('/v1/me/tokens')).then((d) => d.items) });
  const revoke = useMutation({
    mutationFn: (tokenId: string) => call(api.DELETE('/v1/me/tokens/{tokenId}', { params: { path: { tokenId } } })),
    onSuccess: () => { qc.invalidateQueries({ queryKey: ['tokens'] }); toast('Token revoked'); },
    onError: (e) => toast(message(e), 'error'),
  });
  // the server decides by its own clock
  const soon = (tokens.data ?? []).filter((t) => t.expiresSoon);

  return (
    <div className={f.section}>
      <div className={s.actions}>
        <h2 className={f.h2}>API tokens</h2>
        <span className={s.grow} />
        <Button variant="primary" onClick={() => setCreating(true)}>New token</Button>
      </div>
      {soon.map((t) => (
        <div key={t.id} className={f.banner} role="alert">Token “{t.name}” expires on {formatDate(t.expiresAt)}. Make a new one before then.</div>
      ))}
      <Table<Token> caption="API tokens" rows={tokens.data ?? []} rowKey={(t) => t.id} empty="No tokens yet" columns={[
        { key: 'name', header: 'Name', cell: (t) => t.name },
        { key: 'prefix', header: 'Prefix', cell: (t) => <span className={f.mono}>{t.prefix}…</span> },
        { key: 'scope', header: 'Scope', cell: (t) => `${t.access === 'read' ? 'Read' : 'Read and write'} · ${t.allProjects ? 'all projects' : t.projects.join(', ')}` },
        { key: 'created', header: 'Created', cell: (t) => formatDate(t.createdAt) },
        { key: 'expires', header: 'Expires', cell: (t) => (t.expiresAt ? formatDate(t.expiresAt) : <Pill tone="amber">No expiry</Pill>) },
        { key: 'used', header: 'Last used', cell: (t) => (t.lastUsedAt ? formatDate(t.lastUsedAt, true) : 'Never') },
        { key: 'actions', header: '', cell: (t) => <Button size="sm" variant="ghost" onClick={() => revoke.mutate(t.id)}>Revoke</Button> },
      ]} />
      <NewToken open={creating} onClose={() => setCreating(false)} />
    </div>
  );
}

function NewToken({ open, onClose }: { open: boolean; onClose: () => void }) {
  const projects = useMyProjects();
  const qc = useQueryClient();
  const [name, setName] = useState('');
  const [expiry, setExpiry] = useState<'30' | '90' | '365' | 'none'>('90');
  const [access, setAccess] = useState<'read' | 'read_write'>('read');
  const [all, setAll] = useState(true);
  const [chosen, setChosen] = useState<string[]>([]);
  const [secret, setSecret] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const create = useMutation({
    mutationFn: () => call(api.POST('/v1/me/tokens', { body: {
      name: name.trim(), access, allProjects: all, projects: all ? undefined : chosen,
      ...(expiry === 'none' ? { noExpiry: true } : { expiresInDays: Number(expiry) as 30 | 90 | 365 }),
    } })),
    onSuccess: (r) => { setSecret(r.secret); qc.invalidateQueries({ queryKey: ['tokens'] }); },
    onError: (e) => setError(message(e)),
  });
  const close = () => {
    setName(''); setExpiry('90'); setAccess('read'); setAll(true); setChosen([]); setSecret(null); setError(null); setCopied(false);
    onClose();
  };
  const copy = async () => {
    await navigator.clipboard?.writeText(secret ?? '');
    setCopied(true);
  };

  if (secret) {
    return (
      <Dialog open={open} title="Token created" onClose={close} footer={<Button variant="primary" onClick={close}>Done</Button>}>
        <p>Copy it now: this is the only time it is shown.</p>
        <div className={f.secret} data-testid="token-secret">{secret}</div>
        <div><Button onClick={copy}>{copied ? 'Copied' : 'Copy'}</Button></div>
      </Dialog>
    );
  }
  return (
    <Dialog open={open} title="New API token" onClose={close} footer={<>
      <Button onClick={close}>Cancel</Button>
      <Button variant="primary" type="submit" form="new-token" disabled={!name.trim() || create.isPending || (!all && chosen.length === 0)}>Create token</Button>
    </>}>
      <form id="new-token" onSubmit={(e) => { e.preventDefault(); setError(null); create.mutate(); }} noValidate>
        <div className={f.field}>
          <label className={f.label} htmlFor="nt-name">Name</label>
          <input id="nt-name" className={f.input} value={name} onChange={(e) => setName(e.target.value)} autoComplete="off" />
        </div>
        <div className={f.field} style={{ marginTop: 12 }}>
          <label className={f.label} htmlFor="nt-exp">Expires</label>
          <select id="nt-exp" className={f.select} value={expiry} onChange={(e) => setExpiry(e.target.value as typeof expiry)}>
            <option value="30">In 30 days</option>
            <option value="90">In 90 days</option>
            <option value="365">In 365 days</option>
            <option value="none">No expiry</option>
          </select>
          {expiry === 'none' && <span className={f.hint}>A token without expiry is flagged in the list. Revoke it when you no longer need it.</span>}
        </div>
        <div className={f.field} style={{ marginTop: 12 }}>
          <label className={f.label} htmlFor="nt-access">Access</label>
          <select id="nt-access" className={f.select} value={access} onChange={(e) => setAccess(e.target.value as typeof access)}>
            <option value="read">Read only</option>
            <option value="read_write">Read and write</option>
          </select>
        </div>
        <fieldset className={f.field} style={{ marginTop: 12, border: 0, padding: 0 }}>
          <legend className={f.label}>Projects</legend>
          <label className={f.check}><input type="radio" name="nt-scope" checked={all} onChange={() => setAll(true)} /> All my projects</label>
          <label className={f.check}><input type="radio" name="nt-scope" checked={!all} onChange={() => setAll(false)} /> Only these:</label>
          {!all && (projects.data ?? []).filter((p) => p.state === 'active').map((p) => (
            <label key={p.key} className={f.check} style={{ marginLeft: 24 }}>
              <input type="checkbox" checked={chosen.includes(p.key)}
                onChange={(e) => setChosen((c) => (e.target.checked ? [...c, p.key] : c.filter((k) => k !== p.key)))} />
              {p.name} <span className={f.mono}>{p.key}</span>
            </label>
          ))}
        </fieldset>
        {error && <p role="alert" className={f.error} style={{ marginTop: 12 }}>{error}</p>}
      </form>
    </Dialog>
  );
}

function SignOutEverywhere() {
  const toast = useToast();
  const out = useMutation({
    mutationFn: () => call(api.POST('/v1/me/sign-out-everywhere')),
    onSuccess: () => toast('Signed out on every device'),
    onError: (e) => toast(message(e), 'error'),
  });
  return (
    <div className={f.section}>
      <h2 className={f.h2}>Sessions</h2>
      <p className={s.muted}>Ends every session of yours, this one included. API tokens are not affected.</p>
      <div><Button onClick={() => out.mutate()} disabled={out.isPending}>Sign out everywhere</Button></div>
    </div>
  );
}

function ChangePassword() {
  const toast = useToast();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [error, setError] = useState<string | null>(null);
  const change = useMutation({
    mutationFn: () => call(api.POST('/v1/me/password', { body: { currentPassword: current, newPassword: next } })),
    onSuccess: () => {
      setCurrent('');
      setNext('');
      toast('Password changed. Your other sessions are signed out.');
    },
    onError: (e) => setError(message(e)),
  });
  return (
    <form className={f.section} onSubmit={(e) => { e.preventDefault(); setError(null); change.mutate(); }} noValidate>
      <h2 className={f.h2}>Password</h2>
      <div className={f.field}>
        <label className={f.label} htmlFor="pw-current">Current password</label>
        <input id="pw-current" type="password" className={f.input} value={current} onChange={(e) => setCurrent(e.target.value)} autoComplete="current-password" />
      </div>
      <div className={f.field}>
        <label className={f.label} htmlFor="pw-new">New password</label>
        <input id="pw-new" type="password" className={f.input} value={next} onChange={(e) => setNext(e.target.value)} autoComplete="new-password" />
        <span className={f.hint}>At least 10 characters. Your other sessions are signed out.</span>
      </div>
      {error && <p role="alert" className={f.error}>{error}</p>}
      <div><Button variant="primary" type="submit" disabled={!current || !next || change.isPending}>Change password</Button></div>
    </form>
  );
}
