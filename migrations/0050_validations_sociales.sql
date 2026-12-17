-- Une demande `social` (publication Instagram et page Facebook) porte l'image
-- à publier : jusqu'à 6 Mio au lieu de 16 Kio (`MAX_OCTETS_SOCIAL`,
-- src/validation/mod.rs, qui reste seul à décider du genre qui y a droit).
-- SQLite ne change pas un CHECK en place : on refait la table, mêmes colonnes
-- et mêmes contraintes, sauf `octets`.
CREATE TABLE validations_nouvelle (
    id                  TEXT    PRIMARY KEY
        CHECK (length(id) = 32 AND id NOT GLOB '*[^0-9a-f]*'),
    genre               TEXT    NOT NULL CHECK (genre IN ('demande', 'enregistrement')),
    octets              BLOB    NOT NULL CHECK (length(octets) <= 6291456),
    cree_le             INTEGER NOT NULL,
    expire_le           INTEGER NOT NULL,
    statut              TEXT    NOT NULL DEFAULT 'attente'
        CHECK (statut IN ('attente', 'oui', 'non', 'annulee', 'faite', 'echouee',
                          'refusee', 'expiree')),
    reponse             TEXT    CHECK (reponse IS NULL OR length(reponse) <= 8192),
    repondu_le          INTEGER,
    notifie_le          INTEGER,
    resultat            TEXT    CHECK (resultat IS NULL OR length(resultat) <= 2048),
    resultat_notifie_le INTEGER
);
INSERT INTO validations_nouvelle SELECT * FROM validations;
DROP TABLE validations;
ALTER TABLE validations_nouvelle RENAME TO validations;
CREATE INDEX validations_par_statut ON validations (statut, expire_le);
