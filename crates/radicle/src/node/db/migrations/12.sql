create index if not exists "announcements_by_time"
  on "announcements" ("timestamp", "node", "type");
