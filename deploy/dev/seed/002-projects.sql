-- Alpha (everyone but the outsider and the site admin), Beta (admin1 alone) and the archived Gamma.
insert into projects (id, name, state, archived_at, created_by)
values ('20000000-0000-4000-8000-0000000000a1', 'Alpha', 'active', null, '10000000-0000-4000-8000-0000000000a1'),
       ('20000000-0000-4000-8000-0000000000b2', 'Beta', 'active', null, '10000000-0000-4000-8000-0000000000a2'),
       ('20000000-0000-4000-8000-0000000000c3', 'Gamma', 'archived', now(), '10000000-0000-4000-8000-0000000000a1');

insert into project_keys (key, project_id)
values ('alpha', '20000000-0000-4000-8000-0000000000a1'),
       ('beta', '20000000-0000-4000-8000-0000000000b2'),
       ('gamma', '20000000-0000-4000-8000-0000000000c3');

insert into memberships (project_id, user_id, role)
select ('20000000-0000-4000-8000-0000000000' || project)::uuid, ('10000000-0000-4000-8000-0000000000' || who)::uuid, role
from (values ('a1', 'a1', 'owner'), ('a1', 'a2', 'admin'), ('a1', 'a3', 'member'), ('a1', 'a4', 'guest'),
             ('b2', 'a2', 'owner'), ('c3', 'a1', 'owner')) as m (project, who, role);

insert into gates (project_id, gate_no)
select id, n from projects cross join generate_series(0, 6) as n;

-- Someone to add by handle, and an invite that has just expired.
insert into users (id, oidc_issuer, oidc_subject, email, handle, display_name)
values ('10000000-0000-4000-8000-0000000000b1', 'http://keycloak.localhost:8081/realms/test', 'fixture-sam',
        'sam.fixture@example.test', 'sam', 'Sam Fixture');

insert into invites (id, project_id, email, role, invited_by, created_at, expires_at)
values ('30000000-0000-4000-8000-0000000000a1', '20000000-0000-4000-8000-0000000000a1', 'late@example.test', 'member',
        '10000000-0000-4000-8000-0000000000a2', now() - interval '15 days', now() - interval '1 day');

-- the test fixtures count days in Ho Chi Minh City (UTC+7), so day boundaries never fall on UTC midnight
update projects set time_zone = 'Asia/Ho_Chi_Minh';
