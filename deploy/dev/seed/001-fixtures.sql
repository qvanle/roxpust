-- The test users of deploy/dev/keycloak/realm-test.json: the subject of each is its Keycloak user id.
insert into users (id, oidc_issuer, oidc_subject, email, handle, display_name, is_site_admin)
select ('10000000-0000-4000-8000-0000000000' || n)::uuid,
       'http://keycloak.localhost:8081/realms/test',
       '00000000-0000-4000-8000-0000000000' || n,
       handle || '@example.test', handle, name, admin
from (values ('a1', 'owner1', 'Olivia Owner', false),
             ('a2', 'admin1', 'Adam Admin', false),
             ('a3', 'member1', 'Mai Member', false),
             ('a4', 'guest1', 'Gia Guest', false),
             ('a5', 'outsider', 'Oscar Outsider', false),
             ('a6', 'siteadmin', 'Sam Siteadmin', true)) as u (n, handle, name, admin);
