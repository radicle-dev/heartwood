-- Re-evaluate the old materializations from Git in this transaction.
-- A NULL value records a pruned root with unreachable authors.
delete from issues;
alter table issues alter column issue drop not null;
alter table issues add column unreachable_authors text not null;

delete from patches;
alter table patches alter column patch drop not null;
alter table patches add column unreachable_authors text not null;
