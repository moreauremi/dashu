-- Usage de Claude par run : tokens par modèle et par palier, lus dans
-- `transcript.jsonl` (voir `src/memoire/usage.rs`). Les étiquettes du run
-- sont recopiées pour que `GET /api/historique` n'ait pas à joindre `runs`.
-- Pas de clé étrangère : les lignes partent avec le run (`runs::effacer`,
-- `runs::reindexer`), et la table se recalcule depuis les transcriptions.
CREATE TABLE usage_runs (
    chemin TEXT NOT NULL,
    modele TEXT NOT NULL,
    -- `standard` ou `long` (entrée totale au-delà du seuil).
    palier TEXT NOT NULL,
    compte TEXT NOT NULL DEFAULT '',
    agent TEXT NOT NULL DEFAULT '',
    effort TEXT NOT NULL DEFAULT '',
    statut TEXT NOT NULL DEFAULT '',
    debut INTEGER NOT NULL DEFAULT 0,
    duree INTEGER,
    outils INTEGER NOT NULL DEFAULT 0,
    messages INTEGER NOT NULL DEFAULT 0,
    entree INTEGER NOT NULL DEFAULT 0,
    sortie INTEGER NOT NULL DEFAULT 0,
    reflexion INTEGER NOT NULL DEFAULT 0,
    cache_5m INTEGER NOT NULL DEFAULT 0,
    cache_1h INTEGER NOT NULL DEFAULT 0,
    cache_lu INTEGER NOT NULL DEFAULT 0,
    recherches_web INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chemin, modele, palier)
) WITHOUT ROWID;

CREATE INDEX usage_runs_debut ON usage_runs (debut);

-- 1 quand l'usage du run est calculé (même sans aucune ligne) ; les runs
-- reçus avant cette migration sont rattrapés en tâche de fond.
ALTER TABLE runs ADD COLUMN usage_calcule INTEGER NOT NULL DEFAULT 0;
