-- La porte de l'app iPhone (src/appli, ios/ARCHITECTURE.md § 2) : des jetons à
-- part, refusés par l'API et par /mcp, qui ne lisent que `access_tokens`.
--
-- Un téléphone connecté. AUTOINCREMENT : un numéro n'est jamais redonné, sinon
-- la session de l'éditeur d'un téléphone retiré vaudrait pour le suivant.
CREATE TABLE app_autorisations (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id       INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    nom           TEXT    NOT NULL,
    cree_le       INTEGER NOT NULL,
    -- Dernier échange de jetons (un par heure d'usage) ; vide tant que le code
    -- n'a pas été échangé.
    vu_le         INTEGER,
    -- Ces trois valeurs viennent de la session du site qui a dit oui.
    connecte_le   INTEGER NOT NULL,
    session_epoch INTEGER NOT NULL,
    par_microsoft INTEGER NOT NULL
);

CREATE INDEX app_autorisations_by_user ON app_autorisations (user_id);

-- Empreintes SHA-256 seulement. Un jeton utilisé ou remplacé est gardé 30
-- jours : c'est lui qui trahit une copie.
CREATE TABLE app_jetons (
    hash            TEXT    PRIMARY KEY,
    autorisation_id INTEGER NOT NULL REFERENCES app_autorisations (id) ON DELETE CASCADE,
    sorte           TEXT    NOT NULL CHECK (sorte IN ('code', 'acces', 'renouvellement')),
    -- Défi PKCE d'un code.
    defi            TEXT,
    -- Le code ou le renouvellement échangé contre celui-ci.
    issu_de         TEXT,
    -- Vide pour un renouvellement : il vit autant que son autorisation.
    expire_le       INTEGER,
    utilise_le      INTEGER,
    remplace_le     INTEGER
);

CREATE INDEX app_jetons_by_autorisation ON app_jetons (autorisation_id);
CREATE INDEX app_jetons_by_issu_de ON app_jetons (issu_de);
-- Jamais deux suites vivantes pour un téléphone.
CREATE UNIQUE INDEX app_jetons_vivant ON app_jetons (autorisation_id)
    WHERE sorte = 'renouvellement' AND utilise_le IS NULL AND remplace_le IS NULL;

-- L'app s'ouvre école par école (`dashu organisation app <numéro> on`).
ALTER TABLE organisations ADD COLUMN app_ouverte INTEGER NOT NULL DEFAULT 0;
