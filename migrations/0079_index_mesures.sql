-- Trois index, mesurés : une tâche ou une note supprimée cherche les lignes qui
-- la citent (clés étrangères), et le calendrier d'un espace lit ses dates.
CREATE INDEX minuteur_par_tache ON minuteur_seances (task_id) WHERE task_id IS NOT NULL;
CREATE INDEX rev_cartes_par_note ON rev_cartes (note_id) WHERE note_id IS NOT NULL;
CREATE INDEX events_in_space ON events (space_id, starts_at);
