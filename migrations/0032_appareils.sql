-- Appareils connectés (SPEC, « Réglages en menus », lot 5).
--
-- La table des sessions est celle de tower-sessions-sqlx-store, que dashu
-- crée au démarrage (`db::session_store(..).migrate()`) avec exactement ce
-- schéma. Déclarée aussi ici (sans effet si elle existe), pour que les
-- requêtes qui la lisent soient vérifiées à la compilation (`.sqlx`).
CREATE TABLE IF NOT EXISTS sessions
(
    id text primary key not null,
    data blob not null,
    expiry_date integer not null
);

-- Une ligne par session connectée vue depuis cette mise à jour : de quel
-- appareil (User-Agent), depuis quand, dernière activité (notée au plus
-- toutes les cinq minutes). Pas d'adresse IP. Les lignes d'une session
-- disparue sont effacées toutes les heures.
CREATE TABLE user_sessions (
    id           INTEGER PRIMARY KEY,
    session_id   TEXT    NOT NULL UNIQUE,
    user_id      INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at   INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL,
    user_agent   TEXT    NOT NULL DEFAULT ''
);
CREATE INDEX user_sessions_by_user ON user_sessions (user_id, last_seen_at DESC);

-- Génération des sessions du compte : chaque session retient celle de sa
-- connexion ; l'augmenter (« Déconnecter tous les autres appareils »,
-- changement de mot de passe) coupe d'un coup toutes les autres, même
-- celles pas encore vues depuis cette mise à jour.
ALTER TABLE users ADD COLUMN session_epoch INTEGER NOT NULL DEFAULT 0;
