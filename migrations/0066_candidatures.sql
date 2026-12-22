-- Candidatures : stage, alternance ou école (SPEC, « Candidatures »).
-- Personnel : au compte, jamais à un espace, donc jamais lisible par les
-- membres d'un espace partagé. `contact_nom` et `contact_email` sont des
-- données d'un tiers (un recruteur) : facultatives, effacées avec la ligne.
-- Les longueurs et les dates sont vérifiées par le code ; l'étape par la base.
CREATE TABLE cand_candidatures (
    id            INTEGER PRIMARY KEY,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    organisme     TEXT    NOT NULL,
    poste         TEXT    NOT NULL DEFAULT '',
    lien          TEXT    NOT NULL DEFAULT '',
    etape         TEXT    NOT NULL DEFAULT 'a_envoyer'
                  CHECK (etape IN ('a_envoyer', 'envoyee', 'entretien', 'reponse')),
    envoye_le     TEXT,                       -- AAAA-MM-JJ, heure de Paris
    entretien_le  TEXT,                       -- AAAA-MM-JJ
    entretien_a   TEXT,                       -- HH:MM
    reponse_le    TEXT,                       -- AAAA-MM-JJ
    relance_le    TEXT,                       -- dernière relance prévue (AAAA-MM-JJ)
    contact_nom   TEXT    NOT NULL DEFAULT '',
    contact_email TEXT    NOT NULL DEFAULT '',
    note          TEXT    NOT NULL DEFAULT '',
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL
);
CREATE INDEX cand_par_compte ON cand_candidatures (user_id, etape);

-- Pièces jointes prises dans Fichiers (CV, lettre) : un lien, pas une copie.
-- Supprimer le fichier, ou la candidature, retire le lien.
CREATE TABLE cand_fichiers (
    candidature_id INTEGER NOT NULL REFERENCES cand_candidatures (id) ON DELETE CASCADE,
    file_id        INTEGER NOT NULL REFERENCES files (id) ON DELETE CASCADE,
    PRIMARY KEY (candidature_id, file_id)
) WITHOUT ROWID;
CREATE INDEX cand_fichiers_par_fichier ON cand_fichiers (file_id);
