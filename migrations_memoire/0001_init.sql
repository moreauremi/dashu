-- Index de la mémoire de Claude (SPEC, « Mémoire de Claude », modèle de
-- données). Ce n'est qu'un index : le vault (fichiers Markdown) est la source
-- de vérité, et `dashu memoire reindexer` reconstruit notes, liens,
-- recherche et runs à partir des fichiers. Les jetons, les relevés de quota
-- et les révisions, eux, n'existent qu'ici.
--
-- Dates en secondes Unix UTC, comme dans dashu.

-- Une ligne par fichier `<type>/<slug>.md` (ou `archives/<type>/<slug>.md`).
CREATE TABLE notes (
    id INTEGER PRIMARY KEY,
    -- Unique dans tout le vault, tous types confondus, archives comprises.
    slug TEXT NOT NULL UNIQUE,
    -- Chemin du fichier, relatif au vault, séparé par `/`.
    chemin TEXT NOT NULL,
    title TEXT NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('user', 'feedback', 'project', 'reference', 'decision', 'journal', 'index')),
    description TEXT NOT NULL DEFAULT '',
    -- Tableau JSON de textes.
    tags TEXT NOT NULL DEFAULT '[]',
    pinned INTEGER NOT NULL DEFAULT 0,
    -- La révision : 12 premiers caractères hexadécimaux du SHA-256 du fichier.
    hash TEXT NOT NULL,
    -- Date de modification du fichier (nanosecondes) et taille : le balayage
    -- ne relit que les fichiers dont l'une des deux a changé.
    mtime INTEGER NOT NULL DEFAULT 0,
    taille INTEGER NOT NULL DEFAULT 0,
    -- Dates de l'en-tête (AAAA-MM-JJ), telles qu'écrites dans le fichier.
    created TEXT NOT NULL DEFAULT '',
    updated TEXT NOT NULL DEFAULT '',
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    archived_at INTEGER,
    read_count INTEGER NOT NULL DEFAULT 0,
    last_read_at INTEGER
);

CREATE INDEX notes_lectures ON notes (read_count DESC, updated_at DESC);

-- Les `[[liens]]` sortants. Un lien vers une note absente est gardé.
CREATE TABLE links (
    source_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    target_slug TEXT NOT NULL,
    PRIMARY KEY (source_id, target_slug)
) WITHOUT ROWID;

CREATE INDEX links_cible ON links (target_slug);

-- Historique : REVISIONS_GARDEES instantanés par note, le plus ancien
-- effacé au-delà.
CREATE TABLE revisions (
    id INTEGER PRIMARY KEY,
    note_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
    hash TEXT NOT NULL,
    contenu TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE INDEX revisions_note ON revisions (note_id, id);

-- Recherche plein texte ; rowid = notes.id. Poids bm25 donnés à la requête
-- (slug 10, title 8, description 5, body 1, tags 5).
CREATE VIRTUAL TABLE notes_fts USING fts5 (
    slug,
    title,
    description,
    body,
    tags,
    tokenize = 'unicode61 remove_diacritics 2'
);

-- Jetons `mem_…` : seule l'empreinte SHA-256 est gardée.
CREATE TABLE tokens (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    scope TEXT NOT NULL CHECK (scope IN ('lecture', 'journal', 'ecriture')),
    token_hash TEXT NOT NULL UNIQUE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER
);

-- Un run par dossier `<AAAA-MM-JJ>/<HHMMSS>-<agent>` (le chemin sert
-- d'identifiant dans l'API).
CREATE TABLE runs (
    id INTEGER PRIMARY KEY,
    chemin TEXT NOT NULL UNIQUE,
    compte TEXT NOT NULL DEFAULT '',
    agent TEXT NOT NULL DEFAULT '',
    modele TEXT NOT NULL DEFAULT '',
    effort TEXT NOT NULL DEFAULT '',
    tache TEXT NOT NULL DEFAULT '',
    statut TEXT NOT NULL DEFAULT '',
    debut INTEGER NOT NULL DEFAULT 0,
    fin INTEGER,
    -- Secondes, `fin - debut` quand les deux sont connus.
    duree INTEGER,
    outils INTEGER NOT NULL DEFAULT 0,
    tokens INTEGER NOT NULL DEFAULT 0,
    -- Taille totale des fichiers du run, pour le plafond de place.
    taille INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE INDEX runs_date ON runs (created_at);

CREATE TABLE run_fichiers (
    run_id INTEGER NOT NULL REFERENCES runs (id) ON DELETE CASCADE,
    nom TEXT NOT NULL,
    taille INTEGER NOT NULL,
    type TEXT NOT NULL CHECK (type IN ('rapport', 'transcription', 'capture')),
    PRIMARY KEY (run_id, nom)
) WITHOUT ROWID;

-- Dernier relevé par compte et par fenêtre, pas d'historique.
CREATE TABLE quota (
    compte TEXT NOT NULL,
    fenetre TEXT NOT NULL CHECK (fenetre IN ('five_hour', 'seven_day')),
    pourcentage REAL NOT NULL,
    resets_at INTEGER NOT NULL,
    releve_at INTEGER NOT NULL,
    PRIMARY KEY (compte, fenetre)
) WITHOUT ROWID;
