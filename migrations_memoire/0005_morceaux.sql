-- Recherche vectorielle (SPEC, « Recherche vectorielle de la mémoire ») :
-- les textes sont coupés en morceaux, chaque morceau reçoit un vecteur.
-- Ce n'est qu'un index : le vault et les runs sont la source de vérité, et
-- `dashu memoire reindexer` reconstruit les morceaux.

CREATE TABLE morceaux (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL CHECK (source IN ('note', 'run')),
    -- `notes.id` ou `runs.id`, selon la source.
    ref INTEGER NOT NULL,
    numero INTEGER NOT NULL,
    texte TEXT NOT NULL,
    -- Empreinte du texte : un morceau inchangé garde son vecteur.
    hash TEXT NOT NULL,
    -- 384 f32 little-endian ; NULL tant qu'il n'est pas calculé.
    vecteur BLOB,
    -- Révision du modèle qui l'a calculé.
    modele TEXT,
    UNIQUE (source, ref, numero)
);

-- Les morceaux à calculer, pour la tâche de fond.
CREATE INDEX morceaux_attente ON morceaux (id) WHERE vecteur IS NULL;
