-- Agenda et tâches, réglés sur le compte (SPEC, « Réglages en menus », lot 3).
-- Les valeurs par défaut sont celles d'avant.
--   done_tasks      une tâche cochée disparaît : now (tout de suite),
--                   midnight (à minuit), never (reste visible, barrée)
--   cal_start_hour  heure de début de la grille de l'agenda, NULL : 8 h
--   cal_end_hour    heure de fin, NULL : 18 h (un événement en dehors
--                   élargit toujours la grille)
--   cal_week        semaine : auto (le week-end s'il s'y passe quelque
--                   chose), 5 (lundi à vendredi), 7 (lundi à dimanche)
ALTER TABLE users ADD COLUMN done_tasks TEXT NOT NULL DEFAULT 'midnight'
    CHECK (done_tasks IN ('now', 'midnight', 'never'));
ALTER TABLE users ADD COLUMN cal_start_hour INTEGER
    CHECK (cal_start_hour BETWEEN 0 AND 23);
ALTER TABLE users ADD COLUMN cal_end_hour INTEGER
    CHECK (cal_end_hour BETWEEN 1 AND 24);
ALTER TABLE users ADD COLUMN cal_week TEXT NOT NULL DEFAULT 'auto'
    CHECK (cal_week IN ('auto', '5', '7'));
