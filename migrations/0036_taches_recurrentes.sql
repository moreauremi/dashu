-- Tâches récurrentes (SPEC, « Tâches avancées et rappels », lot 3).
--
-- `repeat` : la règle (`daily`, `weekdays`, `weekly:1,3,5`, `monthly:31`),
-- lue et vérifiée par src/tasks/repeat.rs. `next_id` : la tâche suivante,
-- créée quand on coche celle-ci ; une seconde coche n'en crée pas d'autre.
ALTER TABLE tasks ADD COLUMN repeat TEXT
    CHECK (repeat IS NULL OR repeat IN ('daily', 'weekdays')
           OR repeat GLOB 'weekly:[1-7]*' OR repeat GLOB 'monthly:[1-9]*');
ALTER TABLE tasks ADD COLUMN next_id INTEGER REFERENCES tasks (id) ON DELETE SET NULL;
CREATE INDEX tasks_by_next ON tasks (next_id);
