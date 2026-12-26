-- L'agenda d'un groupe (SPEC, « L'agenda d'un groupe ») : une personne colle un
-- lien iCal, puis le partage avec un espace ; tous ses membres en ont les dates.
-- `user_id` reste celui qui a collé le lien, puis le propriétaire de l'espace
-- s'il s'en va. Les agendas déjà rangés dans un espace partagé restent privés.
ALTER TABLE calendar_sources ADD COLUMN partagee INTEGER NOT NULL DEFAULT 0;
CREATE INDEX calendar_sources_by_user ON calendar_sources (user_id);
CREATE INDEX calendar_sources_partagees ON calendar_sources (space_id) WHERE partagee = 1;
-- Le doublon se trouve en une recherche, même si tout un agenda commence à la
-- même heure ; sert aussi tout ce que servait l'index d'avant.
DROP INDEX calendar_events_by_time;
CREATE INDEX calendar_events_by_time ON calendar_events (source_id, starts_at, ends_at, title);

-- L'agenda où un lien a été posé (0087) : lui seul le déplace, tant qu'on le
-- voit. Sinon l'agenda partagé par un autre, avec le même `uid`, le pourrait.
ALTER TABLE moment_liens ADD COLUMN source_id INTEGER;
-- Les liens posés avant : l'agenda du compte qui a cet `uid`.
UPDATE moment_liens SET source_id = (
    SELECT c.source_id FROM calendar_sources s JOIN calendar_events c ON c.source_id = s.id
     WHERE s.user_id = moment_liens.user_id AND c.uid = moment_liens.uid
       AND c.starts_at = moment_liens.debut
     LIMIT 1)
 WHERE uid <> '';

-- Les agendas que chaque compte voit : les siens, et ceux partagés dans ses
-- espaces. Jamais l'adresse, qui est un secret.
CREATE VIEW agendas_vus (user_id, source_id, space_id, partagee, name, last_fetched_at, last_error) AS
    SELECT user_id, id, space_id, 0, name, last_fetched_at, last_error
    FROM calendar_sources WHERE partagee = 0
    UNION ALL
    SELECT sp.user_id, s.id, s.space_id, 1, s.name, s.last_fetched_at, s.last_error
    FROM spaces sp JOIN calendar_sources s ON s.space_id = sp.id AND s.partagee = 1
    UNION ALL
    SELECT m.user_id, s.id, s.space_id, 1, s.name, s.last_fetched_at, s.last_error
    FROM space_members m JOIN calendar_sources s ON s.space_id = m.space_id AND s.partagee = 1;

-- `doublon` : date du groupe que ce compte a déjà dans un agenda à lui, dans un
-- espace en service. La vue d'ensemble la cache, l'espace du groupe la montre,
-- sauf si cet agenda à lui est rangé dans ce même espace.
DROP VIEW agenda_items;
CREATE VIEW agenda_items (user_id, space_id, title, location, starts_at, ends_at, all_day, event_id,
                          source_id, uid, partagee, doublon) AS
    SELECT s.user_id, s.space_id, e.title, e.location, e.starts_at, e.ends_at, e.all_day, NULL,
           e.source_id, e.uid, s.partagee,
           s.partagee AND EXISTS (
               SELECT 1 FROM calendar_sources p JOIN calendar_events pe ON pe.source_id = p.id
               WHERE p.user_id = s.user_id AND p.partagee = 0
                 AND pe.starts_at = e.starts_at AND pe.ends_at = e.ends_at AND pe.title = e.title
                 AND p.space_id NOT IN (SELECT id FROM spaces WHERE archived_at IS NOT NULL OR deleted_at IS NOT NULL))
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
    SELECT user_id, space_id, title, location, starts_at, ends_at, all_day, id, NULL, NULL, 0, 0
    FROM events
    WHERE space_id NOT IN (SELECT id FROM spaces WHERE deleted_at IS NOT NULL);
