import { useEffect, useState } from 'react';
import { message } from '../../api/call';
import { canManage, formatDate, type Project } from '../../app/projects';
import { Button } from '../../components/Button';
import { Pill } from '../../components/Pill';
import { useToast } from '../../components/Toast';
import f from '../../components/Form.module.css';
import s from './Wiki.module.css';
import { useResetTemplate, useSaveTemplate, useTemplates, type DocTemplate } from './api';

/**
 * Settings → Templates (FR-2.2.7, FR-2.2.8): one Markdown template per doc type and cycle sub-doc. Owners and Admins
 * edit them; changes apply to docs created from then on. Reset to built-in drops the project's copy.
 */
export function TemplatesSettings({ project }: { project: Project }) {
  const templates = useTemplates(project.key);
  const [selected, setSelected] = useState('pillar');
  if (templates.isPending) return <p className={s.muted}>Loading…</p>;
  if (templates.error) return <p role="alert">{message(templates.error)}</p>;
  const current = templates.data.find((t) => t.id === selected) ?? templates.data[0];
  const editable = canManage(project.role) && project.state === 'active';
  return (
    <div className={f.section}>
      <p className={s.muted}>A new doc starts from its type's template. Changes apply to docs created from now on.</p>
      <div className={s.templates}>
        <ul aria-label="Templates" className={s.templateList}>
          {templates.data.map((t) => (
            <li key={t.id}>
              <button type="button" aria-current={t.id === current.id ? 'true' : undefined} onClick={() => setSelected(t.id)}>
                {t.label}{t.edited && <Pill tone="blue">Edited</Pill>}
              </button>
            </li>
          ))}
        </ul>
        <Editor key={current.id} projectKey={project.key} template={current} editable={editable} />
      </div>
    </div>
  );
}

function Editor({ projectKey, template, editable }: { projectKey: string; template: DocTemplate; editable: boolean }) {
  const [text, setText] = useState(template.markdown);
  const save = useSaveTemplate(projectKey);
  const reset = useResetTemplate(projectKey);
  const toast = useToast();
  useEffect(() => setText(template.markdown), [template.markdown]);
  const dirty = text !== template.markdown;
  return (
    <div className={s.templateEditor}>
      <label className={f.label} htmlFor="template-md">{template.label} template (Markdown)</label>
      <textarea id="template-md" className={`${f.input} ${f.mono}`} rows={18} value={text} readOnly={!editable}
        onChange={(e) => setText(e.target.value)} />
      <p className={s.muted}>
        {template.edited && template.updatedAt
          ? `Edited by ${template.updatedBy?.displayName ?? 'someone'}, ${formatDate(template.updatedAt, true)}`
          : 'Built-in template'}
      </p>
      {editable && (
        <div className={s.actions}>
          <Button variant="primary" disabled={!dirty || save.isPending}
            onClick={() => save.mutate({ id: template.id, markdown: text }, {
              onSuccess: () => toast('Template saved'), onError: (e) => toast(message(e), 'error'),
            })}>Save</Button>
          <Button disabled={!template.edited || reset.isPending}
            onClick={() => reset.mutate(template.id, {
              onSuccess: () => toast('Reset to built-in'), onError: (e) => toast(message(e), 'error'),
            })}>Reset to built-in</Button>
        </div>
      )}
    </div>
  );
}
