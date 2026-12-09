-- Search (card #222): how far each event reader has got. The search indexer reads events after its row's id, in order.
create table indexer_offsets (
    consumer      text primary key,
    last_event_id bigint not null,
    updated_at    timestamptz not null default now()
);
