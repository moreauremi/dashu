-- Un moment et son fil (SPEC, « Un moment et son fil ») : une note prise, ou
-- une chose notée « pour la prochaine fois », tient à un événement de l'agenda
-- du compte. Les événements reçus par lien sont effacés et recréés à chaque
-- relecture : l'ancre est l'`uid` du flux, ou l'événement créé dans Survol.
-- `titre` et `debut` sont ceux de l'événement ; ils le suivent tant qu'il
-- existe (`calendar::sync::store`, et le déclencheur ci-dessous), puis restent.
CREATE TABLE moment_liens (
    id       INTEGER PRIMARY KEY,
    user_id  INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    note_id  INTEGER REFERENCES notes (id) ON DELETE CASCADE,
    task_id  INTEGER REFERENCES tasks (id) ON DELETE CASCADE,
    event_id INTEGER REFERENCES events (id) ON DELETE SET NULL,
    uid      TEXT    NOT NULL DEFAULT '',
    titre    TEXT    NOT NULL,
    debut    INTEGER NOT NULL,
    CHECK ((note_id IS NULL) <> (task_id IS NULL)),
    UNIQUE (user_id, note_id),
    UNIQUE (user_id, task_id)
);
CREATE INDEX moment_liens_uid ON moment_liens (user_id, uid);
CREATE INDEX calendar_events_uid ON calendar_events (source_id, uid);
CREATE INDEX moment_liens_note ON moment_liens (note_id);
CREATE INDEX moment_liens_tache ON moment_liens (task_id);
CREATE INDEX moment_liens_evenement ON moment_liens (event_id);
CREATE TRIGGER moment_liens_suivent AFTER UPDATE OF title, starts_at ON events BEGIN
    UPDATE moment_liens SET titre = new.title, debut = new.starts_at WHERE event_id = new.id;
END;

-- Le sujet corrigé à la main, pour les prochaines fois : `nom` est celui de
-- l'événement (sans accents ni majuscules) ; `sujet` vide : « aucun ».
CREATE TABLE moment_sujets (
    user_id  INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    space_id INTEGER NOT NULL REFERENCES spaces (id) ON DELETE CASCADE,
    nom      TEXT    NOT NULL,
    sujet    TEXT    NOT NULL,
    PRIMARY KEY (user_id, space_id, nom)
) WITHOUT ROWID;
