import { useState } from 'react';
import { useNavigate } from 'react-router';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../api/client';
import { call, message } from '../../api/call';
import { Button } from '../../components/Button';
import { Dialog } from '../../components/Dialog';
import f from '../../components/Form.module.css';
import { useToast } from '../../components/Toast';
import { useDocTree } from '../wiki/api';
import { CycleNameFields, cycleName } from '../wiki/CycleName';
import { sprintKeys } from './api';

/**
 * New sprint (FR-2.6.1, FR-2.6.2): a sprint is always made with its cycle doc, under a plan; the dialog makes both in
 * one step and opens the new sprint.
 */
export function NewSprintDialog({ projectKey, onClose }: { projectKey: string; onClose: () => void }) {
  const qc = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const tree = useDocTree(projectKey);
  const plans = (tree.data?.items ?? []).filter((d) => d.type === 'plan');
  const [planId, setPlanId] = useState('');
  const [date, setDate] = useState('');
  const [slug, setSlug] = useState('');
  const [start, setStart] = useState('');
  const [end, setEnd] = useState('');
  const [goal, setGoal] = useState('');
  const [error, setError] = useState('');
  const plan = planId || plans[0]?.id || '';
  // the name is optional, but a date and a slug go together
  const name = cycleName(date, slug);
  const half = Boolean(date) !== Boolean(slug.trim());
  const create = useMutation({
    mutationFn: () => call(api.POST('/v1/projects/{key}/sprints', {
      params: { path: { key: projectKey } },
      body: { planId: plan, name: name || undefined, start: start || undefined, end: end || undefined, goal: goal.trim() || undefined },
    })),
    onSuccess: (sp) => {
      toast(`${sp.title} made, with its sprint`);
      void qc.invalidateQueries({ queryKey: sprintKeys.all(projectKey) });
      void qc.invalidateQueries({ queryKey: [projectKey, 'doc'] });
      onClose();
      void navigate(`/${projectKey}/task/-/sprint/${sp.id}`);
    },
    onError: (e) => setError(message(e)),
  });
  const footer = <>
    <Button variant="ghost" onClick={onClose}>Cancel</Button>
    <Button variant="primary" disabled={!plan || half || create.isPending} onClick={() => { setError(''); create.mutate(); }}>
      {create.isPending ? 'Making…' : 'Make sprint'}
    </Button>
  </>;
  return (
    <Dialog open title="New sprint" onClose={onClose} footer={footer}>
      <p>A sprint comes with its cycle doc: this makes the plan's next cycle, with its sub-docs, and its sprint.</p>
      {tree.isSuccess && plans.length === 0
        ? <p role="alert">This project has no plan yet. Make a plan in the wiki first; every cycle sits under one.</p>
        : (
          <>
            <label className={f.field}><span className={f.label}>Plan</span>
              <select value={plan} onChange={(e) => setPlanId(e.target.value)}>
                {plans.map((p) => <option key={p.id} value={p.id}>{p.title}</option>)}
              </select>
            </label>
            <CycleNameFields idPrefix="ns" date={date} slug={slug} onDate={setDate} onSlug={setSlug} />
            {half && <p role="alert" className={f.error}>Give both the date and the slug, or neither.</p>}
            <label className={f.field}><span className={f.label}>Start</span>
              <input type="date" value={start} onChange={(e) => setStart(e.target.value)} />
            </label>
            <label className={f.field}><span className={f.label}>End</span>
              <input type="date" value={end} onChange={(e) => setEnd(e.target.value)} />
            </label>
            <label className={f.field}><span className={f.label}>Goal</span>
              <textarea value={goal} rows={3} onChange={(e) => setGoal(e.target.value)} />
            </label>
          </>
        )}
      {error && <p role="alert" className={f.error}>{error}</p>}
    </Dialog>
  );
}
