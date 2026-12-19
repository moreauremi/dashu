-- Inscription par le lien d'une école (spec du pilote v3, § 8).
--
-- Un lien `/rejoindre/<jeton>` par organisation : seule l'empreinte du jeton
-- est gardée, le lien est réutilisable, révocable, expire (rotation : en créer
-- un révoque l'ancien). Le jeton de vérification de l'adresse (`email_tokens`,
-- genre `inscription_org`) retient l'organisation et le lien d'où vient la
-- demande : le compte est créé dans cette organisation, jamais dans une autre
-- que le formulaire dirait.
--
-- Pas de colonne « adresse canonique » : le compte est toujours créé à
-- l'adresse sans `+alias` (en minuscules), et `users.email` est déjà unique.

-- Plafond de comptes de l'organisation, relevé par paliers (disque).
ALTER TABLE organisations ADD COLUMN max_comptes INTEGER NOT NULL DEFAULT 150;

CREATE TABLE organisation_liens (
    id              INTEGER PRIMARY KEY,
    organisation_id INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    token_hash      TEXT    NOT NULL UNIQUE,
    created_at      INTEGER NOT NULL,
    expires_at      INTEGER NOT NULL,
    revoked_at      INTEGER,
    -- Demandes de courriel acceptées par 24 heures glissantes.
    max_par_jour    INTEGER NOT NULL DEFAULT 150
);
CREATE INDEX organisation_liens_par_organisation ON organisation_liens (organisation_id);

ALTER TABLE email_tokens ADD COLUMN organisation_id INTEGER REFERENCES organisations (id) ON DELETE CASCADE;
ALTER TABLE email_tokens ADD COLUMN lien_id INTEGER REFERENCES organisation_liens (id) ON DELETE SET NULL;
CREATE INDEX email_tokens_lien ON email_tokens (lien_id, created_at) WHERE lien_id IS NOT NULL;

-- Ce que la personne a coché en choisissant son mot de passe.
ALTER TABLE users ADD COLUMN adult_confirmed_at INTEGER;
ALTER TABLE users ADD COLUMN terms_accepted_at INTEGER;
