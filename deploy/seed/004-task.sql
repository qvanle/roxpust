-- AC-3 fixtures (AC-3 "Test fixtures") on top of AC-2's wiki: gate owners, Plan 4's history, Plan 5 with Cycle 20,
-- the sprints of every seeded cycle, stories ALPHA-1 to ALPHA-40, labels and a saved filter.
-- Ported from the prototype's seed; roxpust has no sprint_days table, so Cycle 14's day rows are left out.
-- Users: a1 owner1, a2 admin1, a3 member1, a4 guest1. Docs 4000...0005 Cycle 14, ...0010 Cycle 15 (003-wiki.sql).
-- Dates count from today in alpha's zone (Asia/Ho_Chi_Minh), as the app does, not from the database's UTC date.
begin;

-- Gates 0, 3, 6 owner1; 1, 2, 4 admin1; 5 member1
update gates set owner_user_id = case
    when gate_no in (0, 3, 6) then '10000000-0000-4000-8000-0000000000a1'::uuid
    when gate_no in (1, 2, 4) then '10000000-0000-4000-8000-0000000000a2'::uuid
    else '10000000-0000-4000-8000-0000000000a3'::uuid end
where project_id = '20000000-0000-4000-8000-0000000000a1';

-- Plan 5 (a second plan under Runbooks) with Cycle 20, and Plan 4's six closed cycles 8 to 13
insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, status, ratified_by, ratified_at,
                  created_by, created_at, updated_by, updated_at) values
  ('40000000-0000-4000-8000-000000000006', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000003', 'plan', null, 5, 'Plan 5', 'W', 'ratified',
   '10000000-0000-4000-8000-0000000000a1', now() - interval '8 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '9 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '8 days'),
  ('40000000-0000-4000-8000-000000000060', '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000006', 'cycle', null, 20, 'Cycle 20: 261204-alerts', 'V', 'ratified',
   '10000000-0000-4000-8000-0000000000a2', now() - interval '4 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '6 days', '10000000-0000-4000-8000-0000000000a2', now() - interval '4 days')
on conflict (id) do nothing;

insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, status, ratified_by, ratified_at,
                  created_by, created_at, updated_by, updated_at, cycle_start, cycle_end, goal)
select ('40000000-0000-4000-8000-0000000002' || lpad(n::text, 2, '0'))::uuid, '20000000-0000-4000-8000-0000000000a1', 'chain',
       '40000000-0000-4000-8000-000000000004', 'cycle', null, n, 'Cycle ' || n || ': history-' || n, 'U' || substr('0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ', n + 1, 1), 'ratified',
       '10000000-0000-4000-8000-0000000000a2', now() - ((14 - n) * 14 + 20) * interval '1 day',
       '10000000-0000-4000-8000-0000000000a1', now() - ((14 - n) * 14 + 22) * interval '1 day',
       '10000000-0000-4000-8000-0000000000a2', now() - ((14 - n) * 14 + 20) * interval '1 day',
       (now() at time zone 'Asia/Ho_Chi_Minh')::date - ((14 - n) * 14 + 10), (now() at time zone 'Asia/Ho_Chi_Minh')::date - ((14 - n) * 14), 'History sprint ' || n
from generate_series(8, 13) n
on conflict (id) do nothing;

-- Cycle 20's fixed sub-docs, as every cycle has (FR-2.2.3)
insert into docs (id, project_id, area, parent_id, type, subdoc_kind, number, title, sort_key, created_by, created_at, updated_by, updated_at)
select ('40000000-0000-4000-8000-0000000001' || '6' || k.i)::uuid, '20000000-0000-4000-8000-0000000000a1', 'chain', '40000000-0000-4000-8000-000000000060', 'subdoc', k.kind,
       null, k.title, k.sort_key, '10000000-0000-4000-8000-0000000000a1', now() - interval '6 days', '10000000-0000-4000-8000-0000000000a1', now() - interval '6 days'
from (values ('1', 'brief', 'Brief', 'V'), ('2', 'scope', 'Scope', 'W'), ('3', 'team', 'Team', 'X'),
             ('4', 'risks', 'Risks', 'Y'), ('5', 'kickoff', 'Kickoff', 'Z'), ('6', 'review', 'Review', 'z')) k(i, kind, title, sort_key)
on conflict (id) do nothing;

insert into doc_slugs (project_id, slug, doc_id)
select project_id, regexp_replace(lower(title), '[^a-z0-9]+', '-', 'g'), id from docs
where id in ('40000000-0000-4000-8000-000000000006', '40000000-0000-4000-8000-000000000060')
   or id between '40000000-0000-4000-8000-000000000208' and '40000000-0000-4000-8000-000000000213'
on conflict do nothing;

-- Cycle dates: 14 is Active and ends in 5 days; 15 is Planned (its doc is Draft); 20 is Active
update docs set cycle_start = (now() at time zone 'Asia/Ho_Chi_Minh')::date - 9, cycle_end = (now() at time zone 'Asia/Ho_Chi_Minh')::date + 5, goal = 'Runbooks for every service'
where id = '40000000-0000-4000-8000-000000000005';
update docs set cycle_start = (now() at time zone 'Asia/Ho_Chi_Minh')::date + 6, cycle_end = (now() at time zone 'Asia/Ho_Chi_Minh')::date + 19, goal = 'Runbooks reviewed by on-call'
where id = '40000000-0000-4000-8000-000000000010';
update docs set cycle_start = (now() at time zone 'Asia/Ho_Chi_Minh')::date - 3, cycle_end = (now() at time zone 'Asia/Ho_Chi_Minh')::date + 10, goal = 'Alerts that page the right person'
where id = '40000000-0000-4000-8000-000000000060';
-- raised, never lowered: a seed over a used stack must not hand out numbers again
update projects set plan_seq = greatest(plan_seq, 6), cycle_seq = greatest(cycle_seq, 21), story_seq = greatest(story_seq, 41)
where id = '20000000-0000-4000-8000-0000000000a1';

-- A stack migrated after 003-wiki.sql ran already gave these cycles sprints (0009); the fixtures use fixed ids
delete from sprints where project_id = '20000000-0000-4000-8000-0000000000a1' and id::text not like '50000000-%'
  and cycle_doc_id in (select id from docs where project_id = '20000000-0000-4000-8000-0000000000a1' and type = 'cycle' and id::text like '40000000-%');

-- Sprints: one per cycle doc (FR-2.6.2). Plan 4's history closed with 7, 9, 8, 10, 6 and 9 done (AC-3.5.3)
insert into sprints (id, project_id, cycle_doc_id, state, started_at, started_by, closed_at, closed_by, burndown_final) values
  ('50000000-0000-4000-8000-000000000014', '20000000-0000-4000-8000-0000000000a1', '40000000-0000-4000-8000-000000000005', 'active',
   now() - interval '9 days', '10000000-0000-4000-8000-0000000000a2', null, null, null),
  ('50000000-0000-4000-8000-000000000015', '20000000-0000-4000-8000-0000000000a1', '40000000-0000-4000-8000-000000000010', 'planned',
   null, null, null, null, null),
  ('50000000-0000-4000-8000-000000000020', '20000000-0000-4000-8000-0000000000a1', '40000000-0000-4000-8000-000000000060', 'active',
   now() - interval '3 days', '10000000-0000-4000-8000-0000000000a2', null, null, null)
on conflict (id) do nothing;

insert into sprints (id, project_id, cycle_doc_id, state, started_at, started_by, closed_at, closed_by, burndown_final)
select ('50000000-0000-4000-8000-0000000000' || lpad(h.n::text, 2, '0'))::uuid, '20000000-0000-4000-8000-0000000000a1',
       ('40000000-0000-4000-8000-0000000002' || lpad(h.n::text, 2, '0'))::uuid, 'closed',
       now() - ((14 - h.n) * 14 + 10) * interval '1 day', '10000000-0000-4000-8000-0000000000a2',
       now() - ((14 - h.n) * 14) * interval '1 day', '10000000-0000-4000-8000-0000000000a2',
       jsonb_build_object('done', h.done, 'carried', 0, 'returned', 0, 'days', '[]'::jsonb)
from (values (8, 7), (9, 9), (10, 8), (11, 10), (12, 6), (13, 9)) h(n, done)
on conflict (id) do nothing;

-- Labels infra (blue) and docs (green)
insert into labels (id, project_id, name, color) values
  ('51000000-0000-4000-8000-000000000001', '20000000-0000-4000-8000-0000000000a1', 'infra', '#2563eb'),
  ('51000000-0000-4000-8000-000000000002', '20000000-0000-4000-8000-0000000000a1', 'docs', '#16a34a')
on conflict (id) do nothing;

-- Stories. ALPHA-1: Idea, backlog rank 1. ALPHA-2 to 12 in Cycle 14. ALPHA-13 to 40 in the backlog, tactic Runbooks.
-- Ranks: 'V' plus one base-62 digit, never ending in '0' (SortKeys).
insert into stories (id, project_id, number, title, status, sprint_id, sort_key, assignee_id, priority, due_date, tactic_doc_id,
                     reporter_id, created_at, updated_by, updated_at, done_at)
select ('52000000-0000-4000-8000-0000000000' || lpad(n::text, 2, '0'))::uuid, '20000000-0000-4000-8000-0000000000a1', n,
       case n
         when 1 then 'Write the restart runbook'
         when 2 then 'Page on-call when the queue backs up'
         when 3 then 'Document the failover drill'
         when 4 then 'Automate the disk cleanup'
         else (array['Rotate the TLS certificates', 'Archive old logs', 'Check backup restores', 'Tidy the alert rules',
                     'Review the access list', 'Update the status page', 'Measure cold start time', 'Clean up stale branches'])[1 + n % 8]
              || ' (' || n || ')'
       end,
       case when n = 1 then 'idea' when n = 2 then 'review' when n = 3 then 'ready' when n = 4 then 'implementing'
            when n between 5 and 12 then 'done'
            else (array['idea', 'refining', 'ready', 'specifying'])[1 + n % 4] end,
       case when n between 2 and 12 then '50000000-0000-4000-8000-000000000014'::uuid end,
       'V' || substr('0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz',
                     1 + case when n = 1 then 1 when n between 2 and 12 then n - 1 else n - 11 end, 1),
       case when n = 1 then null when n = 2 then '10000000-0000-4000-8000-0000000000a3'::uuid
            when n between 3 and 12 then '10000000-0000-4000-8000-0000000000a3'::uuid
            when n % 3 = 0 then '10000000-0000-4000-8000-0000000000a3'::uuid
            when n % 3 = 1 then '10000000-0000-4000-8000-0000000000a2'::uuid end,
       case when n <= 12 then 'medium' else (array['urgent', 'high', 'medium', 'low'])[1 + n % 4] end,
       case when n in (15, 22) then (now() at time zone 'Asia/Ho_Chi_Minh')::date - 2 when n in (16, 30) then (now() at time zone 'Asia/Ho_Chi_Minh')::date + 7 end,
       case when n >= 13 then '40000000-0000-4000-8000-000000000003'::uuid end,
       '10000000-0000-4000-8000-0000000000a3', now() - interval '20 days' + n * interval '1 hour',
       '10000000-0000-4000-8000-0000000000a3', now() - interval '20 days' + n * interval '1 hour',
       case when n between 5 and 12 then now() - (13 - n) * interval '1 day' end
from generate_series(1, 40) n
on conflict (id) do nothing;

-- ALPHA-4 blocks ALPHA-3; ALPHA-4 has 2 of 3 sub-tasks done
insert into story_links (id, project_id, from_story_id, to_story_id, kind) values
  ('53000000-0000-4000-8000-000000000001', '20000000-0000-4000-8000-0000000000a1', '52000000-0000-4000-8000-000000000004', '52000000-0000-4000-8000-000000000003', 'blocks')
on conflict (id) do nothing;
insert into subtasks (id, project_id, story_id, title, assignee_id, done, sort_key) values
  ('54000000-0000-4000-8000-000000000001', '20000000-0000-4000-8000-0000000000a1', '52000000-0000-4000-8000-000000000004', 'Find the large directories', null, true, 'V'),
  ('54000000-0000-4000-8000-000000000002', '20000000-0000-4000-8000-0000000000a1', '52000000-0000-4000-8000-000000000004', 'Write the cleanup job', '10000000-0000-4000-8000-0000000000a3', true, 'W'),
  ('54000000-0000-4000-8000-000000000003', '20000000-0000-4000-8000-0000000000a1', '52000000-0000-4000-8000-000000000004', 'Schedule it nightly', null, false, 'X')
on conflict (id) do nothing;

-- Backlog labels: infra on every third story, docs on every fourth
insert into story_labels (project_id, story_id, label_id)
select '20000000-0000-4000-8000-0000000000a1', ('52000000-0000-4000-8000-0000000000' || lpad(n::text, 2, '0'))::uuid, l
from generate_series(13, 40) n
cross join lateral (values (case when n % 3 = 0 then '51000000-0000-4000-8000-000000000001'::uuid end),
                           (case when n % 4 = 0 then '51000000-0000-4000-8000-000000000002'::uuid end)) v(l)
where l is not null
on conflict do nothing;

insert into story_activity (project_id, story_id, actor_user_id, kind, data, at)
select project_id, id, reporter_id, 'created', jsonb_build_object('status', 'idea') || jsonb_strip_nulls(jsonb_build_object('sprint', sprint_id)), created_at from stories
where project_id = '20000000-0000-4000-8000-0000000000a1' and number <= 40
  and not exists (select 1 from story_activity a where a.story_id = stories.id);

-- Saved filter "Ready, unassigned"
insert into saved_filters (id, project_id, name, query, created_by) values
  ('55000000-0000-4000-8000-000000000001', '20000000-0000-4000-8000-0000000000a1', 'Ready, unassigned',
   '{"status": ["ready"], "assignee": ["none"]}', '10000000-0000-4000-8000-0000000000a1')
on conflict (id) do nothing;

commit;

-- Cycle 14's Done stories reached Ready 2 to 4 days before Done, for the Ready-to-Done average (AC-3.5.7)
insert into story_activity (project_id, story_id, actor_user_id, kind, data, at)
select s.project_id, s.id, '10000000-0000-4000-8000-0000000000a3', e.kind, e.data, e.at
from stories s
cross join lateral (values
    ('status', '{"from": "refining", "to": "ready"}'::jsonb, s.done_at - (2 + s.number % 3) * interval '1 day'),
    ('status', '{"from": "review", "to": "done"}'::jsonb, s.done_at)) e(kind, data, at)
where s.project_id = '20000000-0000-4000-8000-0000000000a1' and s.number between 5 and 12 and s.done_at is not null
  and not exists (select 1 from story_activity a where a.story_id = s.id and a.kind = 'status');
