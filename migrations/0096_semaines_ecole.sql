-- Semaines finies de chaque école (`ecole::figer_semaines`), écrites une fois et
-- jamais recalculées. Les nombres sont tels qu'affichés, arrondis à 5 ; NULL :
-- « pas montré ». Ni nombre exact, ni compte. Gardées 90 jours.
CREATE TABLE semaines_ecole (
    organisation_id INTEGER NOT NULL REFERENCES organisations (id) ON DELETE CASCADE,
    -- Le lundi de la semaine, en jour Unix, comme `activite_jour.jour`.
    lundi           INTEGER NOT NULL,
    -- Élèves venus au moins un jour, et au moins trois jours.
    actifs          INTEGER,
    reguliers       INTEGER,
    -- À la fin de la semaine : élèves inactifs depuis 30 jours, et comptes
    -- reliés à Microsoft.
    inactifs        INTEGER,
    microsoft       INTEGER,
    PRIMARY KEY (organisation_id, lundi)
) WITHOUT ROWID;
