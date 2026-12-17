-- Performances (agenda, fichiers). Agenda : la vue `agenda_items` comparait
-- `google_event_id || '@google.com'` à l'UID de chaque cours iCal, une
-- expression qu'aucun index ne sert : chaque cours balayait les événements du
-- compte (650 ms pour 4 000 cours et 300 événements, mesuré). La condition est
-- réécrite pour que `events_by_google` serve la recherche. Mêmes lignes
-- qu'avant : une comparaison exacte (sans majuscules ni jokers), l'UID doit
-- finir par « @google.com » et le reste être l'identifiant Google.
CREATE INDEX events_by_google ON events (user_id, google_event_id)
    WHERE google_event_id IS NOT NULL;

DROP VIEW agenda_items;
CREATE VIEW agenda_items (user_id, space_id, title, location, starts_at, ends_at, all_day, event_id) AS
    SELECT s.user_id, s.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day, NULL
    FROM calendar_events e
    JOIN calendar_sources s ON s.id = e.source_id
    WHERE NOT EXISTS (
        SELECT 1 FROM events ev
        WHERE ev.user_id = s.user_id AND ev.google_event_id IS NOT NULL
          AND substr(e.uid, -11) = '@google.com'
          AND ev.google_event_id = substr(e.uid, 1, length(e.uid) - 11)
    )
      AND s.space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL)
    UNION ALL
    SELECT user_id, space_id, title, location, starts_at, ends_at, all_day, id
    FROM events
    WHERE space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL);

-- Fichiers : le widget du dashboard et la liste d'un dossier cherchent les
-- fichiers vivants (hors onglet Outils) d'un espace, du plus récent au plus
-- ancien. Sans cet index partiel, chaque affichage lisait toutes les lignes
-- de l'espace pour les filtrer et les trier.
CREATE INDEX files_live ON files (space_id, updated_at DESC, id DESC)
    WHERE expires_at IS NULL;
