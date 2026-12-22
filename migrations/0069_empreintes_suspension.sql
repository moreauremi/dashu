-- Un compte suspendu qui se supprime ne se rouvre pas aussitôt avec la même
-- adresse (SPEC, « Signaler et bloquer » ; `src/empreintes.rs`).
--
-- `empreinte` : HMAC de l'adresse canonique, avec une clé dérivée de la clé des
-- notes, qui n'est ni dans la base ni dans ses sauvegardes. Ni l'adresse, ni le
-- nom, ni la raison. C'est encore une donnée personnelle : effacée à la levée,
-- 12 mois après la suspension, ou à la clôture de l'école.
CREATE TABLE empreintes_suspension (
    empreinte       TEXT    PRIMARY KEY,
    suspended_at    INTEGER NOT NULL,
    organisation_id INTEGER REFERENCES organisations (id) ON DELETE CASCADE
);
