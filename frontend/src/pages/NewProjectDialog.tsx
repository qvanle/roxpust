import { useState } from 'react';
import { useNavigate } from 'react-router';
import { ApiError, message } from '../api/call';
import { keyProblem, suggestKey, useCreateProject } from '../app/projects';
import { Button } from '../components/Button';
import { Dialog } from '../components/Dialog';
import f from '../components/Form.module.css';

/** New project: a name and a key; I become its Owner (FR-1.4.1). The key's rules are named when broken (FR-1.4.2). */
export function NewProjectDialog({ open, onClose }: { open: boolean; onClose: () => void }) {
  const [name, setName] = useState('');
  const [key, setKey] = useState('');
  const [keyTouched, setKeyTouched] = useState(false);
  const [error, setError] = useState<{ field: 'name' | 'key' | null; text: string } | null>(null);
  const create = useCreateProject();
  const navigate = useNavigate();

  const effectiveKey = keyTouched ? key : suggestKey(name);
  const close = () => {
    setName('');
    setKey('');
    setKeyTouched(false);
    setError(null);
    onClose();
  };

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!name.trim()) return setError({ field: 'name', text: 'Give the project a name' });
    const local = keyProblem(effectiveKey);
    if (local) return setError({ field: 'key', text: local });
    try {
      const p = await create.mutateAsync({ name: name.trim(), key: effectiveKey });
      close();
      navigate(`/${p.key}`);
    } catch (err) {
      const onKey = err instanceof ApiError && err.code.startsWith('key.');
      setError({ field: onKey ? 'key' : null, text: message(err) });
    }
  };

  return (
    <Dialog open={open} title="New project" onClose={close}
      footer={<>
        <Button onClick={close}>Cancel</Button>
        <Button variant="primary" type="submit" form="new-project" disabled={create.isPending}>Create project</Button>
      </>}>
      <form id="new-project" onSubmit={submit} noValidate>
        <div className={f.field}>
          <label className={f.label} htmlFor="np-name">Name</label>
          <input id="np-name" className={f.input} value={name} onChange={(e) => setName(e.target.value)}
            aria-invalid={error?.field === 'name'} autoComplete="off" />
        </div>
        <div className={f.field} style={{ marginTop: 12 }}>
          <label className={f.label} htmlFor="np-key">Key</label>
          <input id="np-key" className={`${f.input} ${f.mono}`} value={effectiveKey}
            onChange={(e) => { setKeyTouched(true); setKey(e.target.value); }}
            aria-invalid={error?.field === 'key'} aria-describedby="np-key-hint" autoComplete="off" />
          <span id="np-key-hint" className={f.hint}>Used in links: /{effectiveKey || 'key'}/wiki. 2 to 32 lowercase letters, digits or hyphens.</span>
        </div>
        {error && <p role="alert" className={f.error} style={{ marginTop: 12 }}>{error.text}</p>}
      </form>
    </Dialog>
  );
}
