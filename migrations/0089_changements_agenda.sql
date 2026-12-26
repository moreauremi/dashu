-- Ce qu'une relecture a changé dans une date à venir d'un agenda reçu par lien
-- (`calendar::changements`). Effacé quand la date est passée, avant et après.
CREATE TABLE calendar_changes (
    id              INTEGER PRIMARY KEY,
    source_id       INTEGER NOT NULL REFERENCES calendar_sources (id) ON DELETE CASCADE,
    uid             TEXT    NOT NULL,
    -- `a_confirmer` : la date manque dans une seule lecture ; jamais montré.
    -- `beaucoup` : une ligne pour tout l'agenda, sans titre ; ses heures disent
    -- jusqu'à quand la montrer.
    etat            TEXT    NOT NULL CHECK (etat IN ('change', 'annule', 'a_confirmer', 'absent', 'beaucoup')),
    avant_title     TEXT    NOT NULL,
    avant_location  TEXT    NOT NULL,
    avant_starts_at INTEGER NOT NULL,
    avant_ends_at   INTEGER NOT NULL,
    avant_all_day   BOOLEAN NOT NULL,
    -- NULL : la date n'est plus dans l'agenda.
    title           TEXT,
    location        TEXT,
    starts_at       INTEGER,
    ends_at         INTEGER,
    all_day         BOOLEAN,
    -- La dernière lecture d'avant, et celle qui a vu le changement.
    lu_avant        INTEGER NOT NULL,
    lu_a            INTEGER NOT NULL
);
CREATE INDEX calendar_changes_by_source ON calendar_changes (source_id);

-- « J'ai vu », pour chaque personne : un agenda peut être celui d'un groupe.
CREATE TABLE calendar_changes_vus (
    change_id INTEGER NOT NULL REFERENCES calendar_changes (id) ON DELETE CASCADE,
    user_id   INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    PRIMARY KEY (change_id, user_id)
) WITHOUT ROWID;
