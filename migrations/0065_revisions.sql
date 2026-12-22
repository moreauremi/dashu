-- Révisions (src/revisions) : des paquets de fiches (question, réponse), une
-- séance du jour et, pour chaque compte, sa propre progression.
--
-- Le contenu appartient à un espace, comme une note : un paquet créé dans un
-- espace partagé est lu et modifié par tous ses membres (vue `space_access`,
-- jamais de table de partage). La progression, elle, est personnelle : une
-- ligne par compte et par fiche, créée à la première réponse ; sans ligne, la
-- fiche est « nouvelle » pour ce compte. Personne ne lit celle d'un autre.
--
-- Les migrations tournent sans clés étrangères : rien ici ne profite des
-- cascades à l'application, mais tout est neuf. À l'exécution, effacer un
-- espace efface ses paquets, leurs fiches et leurs progressions ; effacer un
-- compte efface sa progression et laisse ses fiches (auteur à NULL), comme
-- les notes que `suppression.rs` transfère à l'hôte.
--
-- Texte brut (échappé à l'affichage), longueurs vérifiées par le code.

CREATE TABLE rev_paquets (
    id         INTEGER PRIMARY KEY,
    space_id   INTEGER NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    created_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    nom        TEXT    NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX rev_paquets_nom ON rev_paquets (space_id, nom COLLATE NOCASE);

CREATE TABLE rev_cartes (
    id         INTEGER PRIMARY KEY,
    paquet_id  INTEGER NOT NULL REFERENCES rev_paquets (id) ON DELETE CASCADE,
    question   TEXT    NOT NULL CHECK (length(question) > 0),
    reponse    TEXT    NOT NULL CHECK (length(reponse) > 0),
    -- La note d'où la fiche vient (bouton « Fiche » de l'éditeur, à venir) :
    -- posée ici pour que le module n'ait qu'une migration.
    note_id    INTEGER REFERENCES notes (id) ON DELETE SET NULL,
    created_by INTEGER REFERENCES users (id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX rev_cartes_paquet ON rev_cartes (paquet_id);

CREATE TABLE rev_progres (
    user_id            INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    carte_id           INTEGER NOT NULL REFERENCES rev_cartes (id) ON DELETE CASCADE,
    -- 0 : ratée à la dernière réponse ; 1 à 5 : l'intervalle atteint.
    etape              INTEGER NOT NULL DEFAULT 0 CHECK (etape BETWEEN 0 AND 5),
    -- AAAA-MM-JJ, jour de Paris.
    echeance           TEXT    NOT NULL,
    premiere_vue_le    TEXT    NOT NULL,
    -- Instant Unix : tri de la séance, et garde contre le double appui.
    derniere_reponse_a INTEGER NOT NULL,
    bonnes             INTEGER NOT NULL DEFAULT 0,
    ratees             INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (user_id, carte_id)
) WITHOUT ROWID;
CREATE INDEX rev_progres_echeance ON rev_progres (user_id, echeance);
CREATE INDEX rev_progres_carte ON rev_progres (carte_id);
