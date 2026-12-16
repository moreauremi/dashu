-- Multi-locataire (SPEC, étapes 4 à 7) : la portée `service` et le
-- locataire d'un jeton. SQLite ne modifie pas un CHECK : on reconstruit la
-- table, en gardant les identifiants. Les jetons existants restent
-- `principal`, avec leur portée.
CREATE TABLE tokens_nouvelle (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    scope TEXT NOT NULL CHECK (scope IN ('lecture', 'journal', 'ecriture', 'service')),
    token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER,
    locataire TEXT NOT NULL DEFAULT 'principal'
);
INSERT INTO tokens_nouvelle (id, name, scope, token_hash, created_at, last_used_at)
    SELECT id, name, scope, token_hash, created_at, last_used_at FROM tokens;
DROP TABLE tokens;
ALTER TABLE tokens_nouvelle RENAME TO tokens;
