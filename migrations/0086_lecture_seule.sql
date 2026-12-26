-- Dans un espace partagé, l'auteur d'une note ou d'un fichier peut le laisser
-- en lecture seule aux autres membres. 0 : tout membre le modifie, comme avant.
-- La règle est dans src/verrou.rs. Une version de l'app d'avant ignore la colonne.
ALTER TABLE notes ADD COLUMN lecture_seule INTEGER NOT NULL DEFAULT 0;
ALTER TABLE files ADD COLUMN lecture_seule INTEGER NOT NULL DEFAULT 0;
