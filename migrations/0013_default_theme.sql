-- New users start on the light theme; people who already chose one keep it.
alter table users alter column theme set default 'light';
