-- Dans le groupe de la classe (organisations.groupe_id), chacun a sa propre
-- coche : un élève qui coche « Rendre le TP » ne le coche pas pour les autres.
-- Ailleurs, et pour une tâche qui se répète (la cocher crée la suivante), la
-- coche reste celle de la tâche.
CREATE TABLE coches (
    task_id INTEGER NOT NULL REFERENCES tasks (id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    etat    TEXT    NOT NULL CHECK (etat IN ('todo', 'doing', 'done')),
    done_at INTEGER,
    PRIMARY KEY (task_id, user_id)
) WITHOUT ROWID;
CREATE INDEX coches_du_compte ON coches (user_id);

CREATE TABLE coches_etapes (
    item_id INTEGER NOT NULL REFERENCES task_items (id) ON DELETE CASCADE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    done    INTEGER NOT NULL,
    PRIMARY KEY (item_id, user_id)
) WITHOUT ROWID;
CREATE INDEX coches_etapes_du_compte ON coches_etapes (user_id);

-- Les tâches où chacun a sa coche : la seule définition de la règle.
CREATE VIEW taches_a_chacun (id) AS
    SELECT id FROM tasks
     WHERE repeat IS NULL
       AND space_id IN (SELECT groupe_id FROM organisations WHERE groupe_id IS NOT NULL);

-- Les tâches telles que chaque compte les voit : `lecteur` a accès à
-- l'espace, et l'état est le sien s'il a sa propre coche.
CREATE VIEW taches_vues AS
    SELECT a.user_id AS lecteur, t.id, t.user_id, t.space_id, t.title,
           t.due_date, t.due_time, t.priority, t.note, t.repeat, t.created_at,
           CASE WHEN c.etat IS NULL THEN t.done ELSE c.etat = 'done' END AS done,
           CASE WHEN c.etat IS NULL THEN t.doing ELSE c.etat = 'doing' END AS doing,
           CASE WHEN c.etat IS NULL THEN t.done_at ELSE c.done_at END AS done_at
      FROM tasks t
      JOIN space_access a ON a.space_id = t.space_id
      LEFT JOIN coches c ON c.task_id = t.id AND c.user_id = a.user_id
                        AND t.id IN (SELECT id FROM taches_a_chacun);

CREATE VIEW etapes_vues AS
    SELECT a.user_id AS lecteur, i.id, i.task_id, i.title, i.position,
           COALESCE(c.done, i.done) AS done
      FROM task_items i
      JOIN tasks t ON t.id = i.task_id
      JOIN space_access a ON a.space_id = t.space_id
      LEFT JOIN coches_etapes c ON c.item_id = i.id AND c.user_id = a.user_id
                               AND t.id IN (SELECT id FROM taches_a_chacun);
