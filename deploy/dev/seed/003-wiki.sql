-- Alpha's wiki and beta's Brand guide, gate owners, plan and cycle numbers.
-- Bodies (blocks) are added by `roxpust seed-content`, from deploy/dev/seed/wiki.
update gates set owner_user_id = '10000000-0000-4000-8000-0000000000a1' where project_id = '20000000-0000-4000-8000-0000000000a1' and gate_no = 0;
update gates set owner_user_id = '10000000-0000-4000-8000-0000000000a2' where project_id = '20000000-0000-4000-8000-0000000000a1' and gate_no = 1;
-- Plan 4 and Cycles 14 and 15 exist, so the next are Plan 5 and Cycle 16
update projects set plan_seq = greatest(plan_seq, 5), cycle_seq = greatest(cycle_seq, 16) where id = '20000000-0000-4000-8000-0000000000a1';

insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, status, ratified_by, ratified_at,
                  created_by, created_at, updated_by, updated_at) values
  ('40000000-0000-4000-8000-000000000001', '20000000-0000-4000-8000-0000000000a1', 'chain', null, 'pillar', null, null, 'Reliability', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '30 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days'),
  ('40000000-0000-4000-8000-000000000002', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000001', 'strategy', null, null, 'Self-serve ops', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '30 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days'),
  ('40000000-0000-4000-8000-000000000003', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000002', 'tactic', null, null, 'Runbooks', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '30 days', '10000000-0000-4000-8000-0000000000a3', now() - interval '20 days'),
  ('40000000-0000-4000-8000-000000000004', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000003', 'plan', null, 4, 'Plan 4', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '30 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '20 days'),
  ('40000000-0000-4000-8000-000000000005', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000004', 'cycle', null, 14, 'Cycle 14: 261130-runbooks', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a2', now() - interval '10 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '12 days', '10000000-0000-4000-8000-0000000000a2', now() - interval '10 days'),
  ('40000000-0000-4000-8000-000000000010', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000004', 'cycle', null, 15, 'Cycle 15: 261214-runbooks', 'W', 'draft',
   null, null, '10000000-0000-4000-8000-0000000000a1', now() - interval '5 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '5 days'),
  ('40000000-0000-4000-8000-000000000020', '20000000-0000-4000-8000-0000000000a1', 'free', null, 'free', null, null, 'Notes', 'V', null,
   null, null, '10000000-0000-4000-8000-0000000000a3', now() - interval '3 days', '10000000-0000-4000-8000-0000000000a3', now() - interval '3 days'),
  ('40000000-0000-4000-8000-000000000030', '20000000-0000-4000-8000-0000000000b2', 'free', null, 'free', null, null, 'Brand guide', 'V', null,
   null, null, '10000000-0000-4000-8000-0000000000a2', now() - interval '3 days', '10000000-0000-4000-8000-0000000000a2', now() - interval '3 days')
on conflict (id) do nothing;

insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, created_by, created_at, updated_by, updated_at) values
  ('40000000-0000-4000-8000-000000000021', '20000000-0000-4000-8000-0000000000a1', 'free', '40000000-0000-4000-8000-000000000020', 'free', null, null, 'Meeting 1', 'V',
   '10000000-0000-4000-8000-0000000000a3', now() - interval '3 days', '10000000-0000-4000-8000-0000000000a3', now() - interval '3 days')
on conflict (id) do nothing;

-- the fixed sub-docs of both cycles, and Cycle 14's dailies
insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, created_by, created_at, updated_by, updated_at)
select ('40000000-0000-4000-8000-0000000001' || c.n || k.i)::uuid, '20000000-0000-4000-8000-0000000000a1', 'chain', c.id::uuid, 'subdoc', k.kind,
       null, k.title, k.sort_key, '10000000-0000-4000-8000-0000000000a1', now() - interval '10 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '10 days'
from (values ('4', '40000000-0000-4000-8000-000000000005'), ('5', '40000000-0000-4000-8000-000000000010')) c(n, id)
cross join (values ('1', 'brief', 'Brief', 'V'), ('2', 'scope', 'Scope', 'W'), ('3', 'team', 'Team', 'X'),
                   ('4', 'risks', 'Risks', 'Y'), ('5', 'kickoff', 'Kickoff', 'Z'), ('6', 'review', 'Review', 'z')) k(i, kind, title, sort_key)
on conflict (id) do nothing;

insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, created_by, created_at, updated_by, updated_at) values
  ('40000000-0000-4000-8000-000000000147', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000005', 'subdoc', 'daily', 1, 'Daily 01', 'Za',
   '10000000-0000-4000-8000-0000000000a3', now() - interval '6 days', '10000000-0000-4000-8000-0000000000a3', now() - interval '6 days'),
  ('40000000-0000-4000-8000-000000000148', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000005', 'subdoc', 'daily', 2, 'Daily 02', 'Zb',
   '10000000-0000-4000-8000-0000000000a3', now() - interval '5 days', '10000000-0000-4000-8000-0000000000a3', now() - interval '5 days')
on conflict (id) do nothing;

insert into doc_slugs (project_id, slug, doc_id) values
  ('20000000-0000-4000-8000-0000000000a1', 'reliability', '40000000-0000-4000-8000-000000000001'),
  ('20000000-0000-4000-8000-0000000000a1', 'self-serve-ops', '40000000-0000-4000-8000-000000000002'),
  ('20000000-0000-4000-8000-0000000000a1', 'runbooks', '40000000-0000-4000-8000-000000000003'),
  ('20000000-0000-4000-8000-0000000000a1', 'plan-4', '40000000-0000-4000-8000-000000000004'),
  ('20000000-0000-4000-8000-0000000000a1', 'cycle-14-261130-runbooks', '40000000-0000-4000-8000-000000000005'),
  ('20000000-0000-4000-8000-0000000000a1', 'cycle-15-261214-runbooks', '40000000-0000-4000-8000-000000000010'),
  ('20000000-0000-4000-8000-0000000000a1', 'notes', '40000000-0000-4000-8000-000000000020'),
  ('20000000-0000-4000-8000-0000000000a1', 'meeting-1', '40000000-0000-4000-8000-000000000021'),
  ('20000000-0000-4000-8000-0000000000a1', 'daily-01', '40000000-0000-4000-8000-000000000147'),
  ('20000000-0000-4000-8000-0000000000a1', 'daily-02', '40000000-0000-4000-8000-000000000148'),
  ('20000000-0000-4000-8000-0000000000b2', 'brand-guide', '40000000-0000-4000-8000-000000000030')
on conflict do nothing;
insert into doc_slugs (project_id, slug, doc_id)
select '20000000-0000-4000-8000-0000000000a1', k.slug || case when c.n = '5' then '-2' else '' end, ('40000000-0000-4000-8000-0000000001' || c.n || k.i)::uuid
from (values ('4'), ('5')) c(n)
cross join (values ('1', 'brief'), ('2', 'scope'), ('3', 'team'), ('4', 'risks'), ('5', 'kickoff'), ('6', 'review')) k(i, slug)
on conflict do nothing;
