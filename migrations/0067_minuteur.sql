-- Minuteur de travail (SPEC, « Minuteur de travail ») : une ligne par séance
-- et par compte. Personnel : au compte, jamais lu par un autre.
--   phase       travail (courante ou suspendue), pause (la pause qui suit), fini
--   debut       début du segment qui court (heure Unix) ; NULL : suspendue ou finie
--   cumul_s     secondes de la phase déjà écoulées avant ce segment
--   travail_s   temps de travail définitif, rempli en quittant la phase travail
--   fin_travail fin naturelle du travail (pour la notification) ; NULL sinon
-- La tâche et l'espace passent à NULL s'ils sont supprimés ; le titre reste.
CREATE TABLE minuteur_seances (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    task_id     INTEGER REFERENCES tasks (id) ON DELETE SET NULL,
    space_id    INTEGER REFERENCES spaces (id) ON DELETE SET NULL,
    titre       TEXT    NOT NULL DEFAULT '',
    phase       TEXT    NOT NULL DEFAULT 'travail'
                CHECK (phase IN ('travail', 'pause', 'fini')),
    duree_s     INTEGER NOT NULL CHECK (duree_s BETWEEN 60 AND 14400),
    pause_s     INTEGER NOT NULL CHECK (pause_s BETWEEN 60 AND 1800),
    debut       INTEGER,
    cumul_s     INTEGER NOT NULL DEFAULT 0,
    travail_s   INTEGER NOT NULL DEFAULT 0,
    fin_travail INTEGER,
    fin         INTEGER,
    created_at  INTEGER NOT NULL
);
-- Une seule séance non finie par compte : deux démarrages à la fois, un seul gagne.
CREATE UNIQUE INDEX minuteur_une_active ON minuteur_seances (user_id) WHERE phase <> 'fini';
CREATE INDEX minuteur_par_jour ON minuteur_seances (user_id, created_at);
