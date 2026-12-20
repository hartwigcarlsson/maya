-- Uppgifter om den här installationen. Tabellen har alltid exakt en rad.
CREATE TABLE instance (
    singleton   INTEGER PRIMARY KEY CHECK (singleton = 1),
    instance_id TEXT NOT NULL,
    created_at  TEXT NOT NULL -- UTC enligt RFC 3339
) STRICT;

INSERT INTO instance (singleton, instance_id, created_at)
VALUES (1, lower(hex(randomblob(16))), strftime('%Y-%m-%dT%H:%M:%SZ', 'now'));

CREATE TRIGGER instance_is_permanent
BEFORE DELETE ON instance
BEGIN
    SELECT RAISE(ABORT, 'instance must keep its row');
END;
