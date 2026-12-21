-- SHA-1-only builds cache signed inventories without updating SHA-256
-- routes. Older databases do not record which build handled each one.
alter table announcements add column sha256_pending integer not null default 0;
update announcements set sha256_pending = 1 where type = 'inventory';
