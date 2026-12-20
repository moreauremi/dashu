-- Annuaire « Mon école » (spec agent-elodie-perrin-spec-annuaire-messagerie,
-- lot A, 20 décembre 2026).

-- Fermé par défaut : l'annuaire d'une école ne s'ouvre qu'après l'avenant de
-- l'école et le préavis aux comptes existants (dashu organisation annuaire).
ALTER TABLE organisations ADD COLUMN annuaire_ecole INTEGER NOT NULL DEFAULT 0;

-- La photo n'est montrée aux camarades que si la personne coche la case
-- (décochée par défaut, CNIL).
ALTER TABLE users ADD COLUMN annuaire_photo INTEGER NOT NULL DEFAULT 0;
