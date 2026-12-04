-- Durée de la corbeille, réglée par compte (SPEC, « Réglages en menus »,
-- lot 4) : 7, 30 (comme avant) ou 90 jours. La corbeille d'un espace suit
-- le réglage de son propriétaire, y compris pour ce qu'un membre y a
-- supprimé.
ALTER TABLE users ADD COLUMN trash_days INTEGER NOT NULL DEFAULT 30
    CHECK (trash_days IN (7, 30, 90));
