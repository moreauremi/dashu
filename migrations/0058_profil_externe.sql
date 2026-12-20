-- Profil pré-rempli par Google ou Microsoft (20 décembre 2026) : la date de
-- la seule tentative. Posée dès que la complétion est tentée, même si rien
-- n'est venu : ce que la personne retire ensuite ne revient pas.
ALTER TABLE users ADD COLUMN profil_externe_le INTEGER;
