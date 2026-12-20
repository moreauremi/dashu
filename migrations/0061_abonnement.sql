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
    -- Montant remboursé par la rétractation (centimes) : posé dès que Stripe
    -- a remboursé ; un nouvel essai ne refait alors que la résiliation.
    retractation_rembourse INTEGER,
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

-- Abonnements Stripe d'un compte supprimé alors que le paiement était
-- éteint (droit à l'effacement : la suppression ne se bloque pas). Rémi les
-- résilie à la main dans Stripe : `dashu abonnement orphelins`. Identifiants
-- Stripe seulement, rien du compte.
CREATE TABLE stripe_orphelins (
    abonnement_stripe TEXT,
    client_stripe     TEXT    NOT NULL,
    note_le           INTEGER NOT NULL
);
