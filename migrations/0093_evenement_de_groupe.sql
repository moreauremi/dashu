-- Un événement créé dans un espace partagé, montré à tout le groupe si son auteur
-- le choisit (SPEC, « Un événement pour le groupe »). Ceux d'avant restent privés.
ALTER TABLE events ADD COLUMN partage INTEGER NOT NULL DEFAULT 0;
CREATE INDEX events_partages ON events (space_id, starts_at) WHERE partage = 1;

-- Il redevient privé dès qu'il change d'espace, quel que soit le chemin (modifié,
-- versé, rendu à son auteur) : l'espace d'arrivée a ses propres membres.
CREATE TRIGGER events_prives_ailleurs AFTER UPDATE OF space_id ON events
WHEN new.partage = 1 AND new.space_id <> old.space_id BEGIN
    UPDATE events SET partage = 0 WHERE id = new.id;
END;
-- De même quand son auteur quitte le groupe, ou quand le groupe n'a plus personne :
-- ceux qui rejoindraient l'espace ensuite n'en sont pas la suite.
CREATE TRIGGER events_prives_au_depart AFTER DELETE ON space_members BEGIN
    UPDATE events SET partage = 0
     WHERE space_id = old.space_id AND partage = 1
       AND (user_id = old.user_id
            OR NOT EXISTS (SELECT 1 FROM space_members WHERE space_id = old.space_id));
END;

-- La note d'un membre suit l'événement du groupe tant qu'il le voit. Redevenu
-- privé, son nouveau titre ne va plus chez les autres.
DROP TRIGGER moment_liens_suivent;
CREATE TRIGGER moment_liens_suivent AFTER UPDATE OF title, starts_at ON events BEGIN
    UPDATE moment_liens SET titre = new.title, debut = new.starts_at
     WHERE event_id = new.id
       AND (user_id = new.user_id
            OR new.partage = 1 AND new.space_id = old.space_id
               AND EXISTS (SELECT 1 FROM space_access a
                            WHERE a.user_id = moment_liens.user_id AND a.space_id = new.space_id));
END;

-- Les événements que chaque compte voit : les siens, et ceux montrés au groupe
-- dans ses espaces en service. `auteur` : le nom de la personne, jamais son
-- adresse (comme `spaces::nom_vu_par_un_autre`) ; vide pour les siens.
CREATE VIEW evenements_vus (user_id, id, space_id, title, location, starts_at, ends_at, all_day, auteur) AS
    SELECT user_id, id, space_id, title, location, starts_at, ends_at, all_day, NULL
    FROM events
    UNION ALL
    SELECT s.user_id, e.id, e.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day,
           COALESCE(NULLIF(trim(u.first_name || ' ' || u.last_name), ''), '@' || u.username, 'Un compte')
    FROM spaces s
    JOIN events e ON e.space_id = s.id AND e.partage = 1 AND e.user_id <> s.user_id
    JOIN users u ON u.id = e.user_id
    WHERE s.archived_at IS NULL AND s.deleted_at IS NULL
    UNION ALL
    SELECT m.user_id, e.id, e.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day,
           COALESCE(NULLIF(trim(u.first_name || ' ' || u.last_name), ''), '@' || u.username, 'Un compte')
    FROM space_members m
    JOIN spaces s ON s.id = m.space_id AND s.archived_at IS NULL AND s.deleted_at IS NULL
    JOIN events e ON e.space_id = m.space_id AND e.partage = 1 AND e.user_id <> m.user_id
    JOIN users u ON u.id = e.user_id;

-- La vue de 0088, avec les événements du groupe : `partagee` et `auteur` y disent
-- qu'ils sont à un autre.
DROP VIEW agenda_items;
CREATE VIEW agenda_items (user_id, space_id, title, location, starts_at, ends_at, all_day, event_id,
                          source_id, uid, partagee, doublon, auteur) AS
    SELECT s.user_id, s.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day, NULL,
           e.source_id, e.uid, s.partagee,
           s.partagee AND EXISTS (
               SELECT 1 FROM calendar_sources p JOIN calendar_events pe ON pe.source_id = p.id
               WHERE p.user_id = s.user_id AND p.partagee = 0
                 AND pe.starts_at = e.starts_at AND pe.ends_at = e.ends_at AND pe.title = e.title
                 AND p.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL)),
           NULL
    FROM agendas_vus s
    JOIN calendar_events e ON e.source_id = s.source_id
    WHERE NOT EXISTS (
        SELECT 1 FROM events ev
        WHERE ev.user_id = s.user_id AND ev.google_event_id IS NOT NULL
          AND substr(e.uid, -11) = '@google.com'
          AND ev.google_event_id = substr(e.uid, 1, length(e.uid) - 11)
    )
      AND s.space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL)
      AND NOT (s.partagee AND EXISTS (
          SELECT 1 FROM calendar_sources p JOIN calendar_events pe ON pe.source_id = p.id
          WHERE p.user_id = s.user_id AND p.partagee = 0 AND p.space_id = s.space_id
            AND pe.starts_at = e.starts_at AND pe.ends_at = e.ends_at AND pe.title = e.title))
    UNION ALL
    SELECT user_id, space_id, title, location, starts_at, ends_at, all_day, id, NULL, NULL,
           auteur IS NOT NULL, 0, auteur
    FROM evenements_vus
    WHERE space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL);
