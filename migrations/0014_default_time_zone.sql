-- New projects count their days in UTC until an Owner picks a zone in Settings.
alter table projects alter column time_zone set default 'UTC';
