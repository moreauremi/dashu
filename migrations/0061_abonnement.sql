-- Abonnement payant par Stripe (`abonnement`, décision de Rémi du 20 déc. 2026).
-- Aucune donnée de carte ici : Stripe Checkout et le portail client les
-- gardent. Le webhook signé tient ces lignes à jour.

-- Un abonnement par compte : le client Stripe (`cus_…`), l'abonnement
-- (`sub_…`), son état tel que Stripe le donne (`active`, `past_due`,
-- `canceled`…), le prix (donc le palier), la fin de la période payée, et
-- `termine_le` : quand il a cessé d'être actif (lecture seule ensuite).
-- `niveau` : `premium` ou `ultra`, celui du prix (src/abonnement.rs) ; il
-- ne vaut que si l'abonnement est actif.
CREATE TABLE abonnements (
    compte_id          INTEGER PRIMARY KEY REFERENCES users (id) ON DELETE CASCADE,
    client_stripe      TEXT    NOT NULL UNIQUE,
    abonnement_stripe  TEXT,
    statut             TEXT    NOT NULL DEFAULT 'aucun',
    prix               TEXT,
    fin_periode        INTEGER,
    resilie_fin_periode INTEGER NOT NULL DEFAULT 0,
    termine_le         INTEGER,
    paiement_refuse_le INTEGER,
    niveau             TEXT,
    -- Début de l'abonnement (`start_date`) : la rétractation vaut 14 jours.
    debut              INTEGER,
    retracte_le        INTEGER,
    maj_le             INTEGER NOT NULL
);

-- Demandes expresses de début immédiat (rétractation, art. L221-25 du code
-- de la consommation) : une ligne par passage vers Checkout, case cochée.
CREATE TABLE abonnement_demandes (
    id        INTEGER PRIMARY KEY,
    compte_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    palier    TEXT    NOT NULL,
    demande_le INTEGER NOT NULL,
    -- Envoyé à Stripe à la place du numéro de compte (que SQLite peut
    -- redonner à un autre compte après une suppression) ; part avec le compte.
    jeton     TEXT    NOT NULL UNIQUE
);

-- Événements déjà traités (idempotence : Stripe peut renvoyer le même).
CREATE TABLE stripe_evenements (
    id      TEXT    PRIMARY KEY,
    type    TEXT    NOT NULL,
    recu_le INTEGER NOT NULL
);

-- Options Premium d'une école (avenant signé) : ses comptes voient les
-- modules réservés grisés avec « Passer à Premium », et les ont une fois
-- abonnés. Fermé par défaut : rien ne change (`dashu organisation premium`).
ALTER TABLE organisations ADD COLUMN options_premium INTEGER NOT NULL DEFAULT 0;

-- Connecteur Claude et API : Premium et Ultra quand le paiement est allumé.
-- Les comptes personnels d'avant (sans essai) le gardent par une
-- autorisation, comme `dashu tools grant api` (décision de Rémi, 20 déc.).
INSERT OR IGNORE INTO tool_grants (user_id, tool, granted_at)
SELECT id, 'api', CAST(strftime('%s', 'now') AS INTEGER)
  FROM users WHERE organisation_id IS NULL AND essai_jusqu_au IS NULL;
