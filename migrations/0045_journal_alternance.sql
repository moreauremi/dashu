-- Journal d'alternance : une ligne par jour et par compte (SPEC, « Journal »).
-- Personnel : au compte, pas à un espace. Texte brut, échappé à l'affichage ;
-- longueurs vérifiées par le code.
CREATE TABLE journal_jours (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    jour        TEXT    NOT NULL,                     -- AAAA-MM-JJ, heure de Paris
    lieu        TEXT    NOT NULL DEFAULT 'entreprise'
                CHECK (lieu IN ('entreprise', 'ecole', 'autre')),
    missions    TEXT    NOT NULL DEFAULT '',
    appris      TEXT    NOT NULL DEFAULT '',
    difficultes TEXT    NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);
CREATE UNIQUE INDEX journal_jours_jour ON journal_jours (user_id, jour);
