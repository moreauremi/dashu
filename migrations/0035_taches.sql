-- Tâches avancées et rappels, lot 2 (SPEC) : la page Tâches en Kanban, et le
-- détail d'une tâche.
--   doing     1 : dans la colonne « En cours » (une tâche cochée n'y est plus)
--   due_time  heure d'échéance, « HH:MM », heure de Paris ; NULL : le jour seul
--   priority  low, normal, high
--   note      texte libre
ALTER TABLE tasks ADD COLUMN doing INTEGER NOT NULL DEFAULT 0;
ALTER TABLE tasks ADD COLUMN due_time TEXT
    CHECK (due_time IS NULL OR due_time GLOB '[0-2][0-9]:[0-5][0-9]');
ALTER TABLE tasks ADD COLUMN priority TEXT NOT NULL DEFAULT 'normal'
    CHECK (priority IN ('low', 'normal', 'high'));
ALTER TABLE tasks ADD COLUMN note TEXT NOT NULL DEFAULT '';

-- Sous-tâches : une petite liste à cocher, dans l'ordre d'ajout.
CREATE TABLE task_items (
    id       INTEGER PRIMARY KEY,
    task_id  INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    title    TEXT    NOT NULL,
    done     INTEGER NOT NULL DEFAULT 0,
    position INTEGER NOT NULL
);
CREATE INDEX task_items_by_task ON task_items (task_id, position);
