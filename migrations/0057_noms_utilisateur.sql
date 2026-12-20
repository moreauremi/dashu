-- Noms d'utilisateur (spec agent-elodie-perrin-spec-pseudo-lien-invite, A, 19
-- décembre 2026) : un nom unique par compte, pour se retrouver sans partager
-- son adresse. Noyau seulement : le partage entre écoles (annuaire ouvert)
-- reste fermé, les déclencheurs d'isolement de 0052 et 0055 ne changent pas.

-- Minuscules ASCII, 3 à 24 signes ; jamais un `.`, `_` ou `-` au début ou à la
-- fin, ni deux de suite. NULL : pas encore choisi (comptes existants). Le code
-- garde la liste des noms réservés (src/noms.rs), la base seulement le format.
ALTER TABLE users ADD COLUMN username TEXT
    CHECK (username IS NULL OR (length(username) BETWEEN 3 AND 24
        AND username NOT GLOB '*[^a-z0-9._-]*'
        AND username NOT GLOB '[._-]*' AND username NOT GLOB '*[._-]'
        AND username NOT GLOB '*[._-][._-]*'));
CREATE UNIQUE INDEX users_username ON users (username) WHERE username IS NOT NULL;
-- Date du dernier choix : un nouveau changement attend 30 jours.
ALTER TABLE users ADD COLUMN username_change_le INTEGER;
-- « Me trouver par mon nom d'utilisateur » (réglage du profil).
ALTER TABLE users ADD COLUMN trouvable INTEGER NOT NULL DEFAULT 1;

-- Recherches de comptes tentées (au plus 60 par heure et par compte) : sinon
-- la recherche sert à énumérer les comptes. Lignes d'une heure effacées à la
-- recherche suivante.
CREATE TABLE recherches_tentees (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
CREATE INDEX recherches_tentees_par_compte ON recherches_tentees (user_id, at);
