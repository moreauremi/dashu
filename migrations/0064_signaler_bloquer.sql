-- Signaler et bloquer (SPEC, « Signaler et bloquer », 22 décembre 2026).

-- Compte suspendu : coupé partout (`AppState::is_allowed`), données gardées.
-- Le motif est lu par la personne à la connexion.
ALTER TABLE users ADD COLUMN suspended_at INTEGER;
ALTER TABLE users ADD COLUMN suspension_motif TEXT;

-- Compte ordinaire tenu par un administrateur de Survol (son compte d'élève,
-- par exemple : un compte `is_admin` n'est jamais dans une école, 0052). Un
-- signalement qui le vise ne revient pas à cet administrateur. Se pose par
-- `dashu organisation compte-admin`.
ALTER TABLE users ADD COLUMN compte_admin INTEGER NOT NULL DEFAULT 0;

CREATE TABLE blocages (
    user_id    INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    bloque_id  INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, bloque_id),
    CHECK (user_id != bloque_id)
);
CREATE INDEX blocages_bloque ON blocages (bloque_id);

-- Un blocage vaut dans les deux sens, quel que soit celui qui l'a posé.
CREATE VIEW blocages_mutuels (user_id, autre_id) AS
    SELECT user_id, bloque_id FROM blocages
    UNION ALL
    SELECT bloque_id, user_id FROM blocages;

-- Ni invitation ni entrée dans un espace entre deux comptes bloqués, par
-- quelque chemin que ce soit (`organisations::refus_de_la_base`).
CREATE TRIGGER space_invitations_blocage BEFORE INSERT ON space_invitations
BEGIN SELECT RAISE(ABORT, 'comptes bloqués')
 WHERE EXISTS (SELECT 1 FROM spaces s JOIN blocages_mutuels b
                 ON b.user_id = s.user_id AND b.autre_id = NEW.user_id
               WHERE s.id = NEW.space_id);
END;
CREATE TRIGGER space_members_blocage BEFORE INSERT ON space_members
BEGIN SELECT RAISE(ABORT, 'comptes bloqués')
 WHERE EXISTS (SELECT 1 FROM spaces s JOIN blocages_mutuels b
                 ON b.user_id = s.user_id AND b.autre_id = NEW.user_id
               WHERE s.id = NEW.space_id);
END;

-- `libelle`, `passage` et `texte` sont chiffrés avec la clé des notes : une
-- note signalée ne se relit pas en clair dans la base.
CREATE TABLE signalements (
    id                INTEGER PRIMARY KEY,
    created_at        INTEGER NOT NULL,
    auteur_id         INTEGER REFERENCES users (id) ON DELETE SET NULL,
    -- École de l'auteur.
    organisation_id   INTEGER REFERENCES organisations (id) ON DELETE SET NULL,
    -- `note`, `espace` ou `profil` : la liste vit dans `signalements::cible`,
    -- pour qu'un module (paquet de révisions…) en ajoute sans refaire la table.
    cible_type        TEXT    NOT NULL,
    cible_id          INTEGER NOT NULL,
    -- Espace de la note au moment du signalement.
    space_id          INTEGER,
    vise_id           INTEGER REFERENCES users (id) ON DELETE SET NULL,
    motif             TEXT    NOT NULL,
    libelle           TEXT    NOT NULL DEFAULT '',
    passage           TEXT,
    passage_trouve    INTEGER NOT NULL DEFAULT 0,
    texte             TEXT,
    ecole_prevenue_at INTEGER,
    traite_at         INTEGER,
    -- Vise un administrateur de Survol : remis au référent de l'école seul.
    referent          INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX signalements_ouvert ON signalements (auteur_id, cible_type, cible_id)
    WHERE traite_at IS NULL;
CREATE INDEX signalements_auteur ON signalements (auteur_id, created_at);
CREATE INDEX signalements_vise ON signalements (vise_id);
CREATE INDEX signalements_ecole ON signalements (organisation_id) WHERE ecole_prevenue_at IS NOT NULL;

-- Ce que l'administrateur de Survol peut lire et décider : tout ce qu'il fait
-- passe par cette vue, jamais par la table. Rien de ce qui le vise n'y est.
CREATE VIEW signalements_admin AS
    SELECT s.* FROM signalements s
     WHERE s.referent = 0
       AND NOT EXISTS (SELECT 1 FROM users v
                        WHERE v.id = s.vise_id AND (v.is_admin = 1 OR v.compte_admin = 1));

-- Le journal : une ligne par décision, jamais modifiée.
CREATE TABLE signalement_decisions (
    id             INTEGER PRIMARY KEY,
    signalement_id INTEGER NOT NULL REFERENCES signalements (id) ON DELETE CASCADE,
    action         TEXT    NOT NULL CHECK (action IN ('classer', 'retirer', 'suspendre', 'reactiver', 'ecole')),
    raison         TEXT    NOT NULL,
    par_id         INTEGER REFERENCES users (id) ON DELETE SET NULL,
    at             INTEGER NOT NULL
);
CREATE INDEX signalement_decisions_signalement ON signalement_decisions (signalement_id);
