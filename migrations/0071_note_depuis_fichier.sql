-- Un fichier Markdown devenu note (« Modifier comme une note ») : la note
-- garde le numéro de l'original, mis à la corbeille. Rejouer la demande
-- retrouve la note au lieu d'en créer une seconde. Jamais montré ; effacé
-- (SET NULL) quand l'original est vidé de la corbeille.
ALTER TABLE notes ADD COLUMN source_file_id INTEGER REFERENCES files (id) ON DELETE SET NULL;
CREATE INDEX notes_par_fichier_source ON notes (source_file_id) WHERE source_file_id IS NOT NULL;
