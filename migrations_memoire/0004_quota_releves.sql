-- Historique des relevés de quota : un point par compte, fenêtre et tranche
-- de 5 minutes (la barre d'état en enverrait sinon un par minute). La table
-- `quota` garde toujours le dernier relevé seulement ; celle-ci sert aux
-- courbes de l'Historique. Rétention : 90 jours (`quota::purger_releves`).
CREATE TABLE quota_releves (
    compte TEXT NOT NULL,
    fenetre TEXT NOT NULL,
    -- `releve_at / 300` : la tranche de 5 minutes du point.
    tranche INTEGER NOT NULL,
    pourcentage REAL NOT NULL,
    resets_at INTEGER NOT NULL,
    releve_at INTEGER NOT NULL,
    PRIMARY KEY (compte, fenetre, tranche)
) WITHOUT ROWID;

CREATE INDEX quota_releves_at ON quota_releves (releve_at);
