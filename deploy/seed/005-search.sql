-- Last: an event for every seeded doc and story, so the search indexer reads them whenever its tick falls. The rows
-- above are written straight to the tables, and a tick during the load could otherwise build the index half-filled.
insert into events (project_id, topic, kind, payload)
select project_id, 'doc', 'doc.seeded', jsonb_build_object('id', id) from docs where deleted_at is null;
insert into events (project_id, topic, kind, payload)
select project_id, 'story', 'story.seeded', jsonb_build_object('id', id) from stories where deleted_at is null;
