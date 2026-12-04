-- Rappels sur l'iPhone : notifications web (SPEC, « Réglages en menus »,
-- lot 7). Les clés VAPID du serveur sont dans `instance_settings` (la
-- privée chiffrée, comme le secret Google), créées au premier besoin.

-- Un appareil abonné : l'adresse que son navigateur a obtenue du service de
-- notification (Apple, Google, Mozilla, Microsoft seulement), et ses clés
-- de chiffrement. Une adresse qui répond « disparue » (404, 410) est effacée.
CREATE TABLE push_subscriptions (
    id          INTEGER PRIMARY KEY,
    user_id     INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    endpoint    TEXT    NOT NULL UNIQUE,
    p256dh      TEXT    NOT NULL,
    auth        TEXT    NOT NULL,
    user_agent  TEXT    NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    last_ok_at  INTEGER,
    last_error  TEXT
);
CREATE INDEX push_subscriptions_by_user ON push_subscriptions (user_id);

-- Rappels déjà partis : un rappel ne part qu'une fois (clé : « taches:
-- 2026-12-05 », « evenement:12:1765184400 »…). Effacés après trois jours.
CREATE TABLE push_sent (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    key     TEXT    NOT NULL,
    sent_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, key)
);

-- Ce qui est rappelé, par compte :
--   remind_tasks_hour  heure du rappel des tâches du jour (NULL : coupé)
--   remind_events      minutes avant un événement de dashu (0 : coupé)
--   remind_courses     minutes avant un cours des agendas iCal (0 : coupé)
ALTER TABLE users ADD COLUMN remind_tasks_hour INTEGER DEFAULT 8
    CHECK (remind_tasks_hour BETWEEN 5 AND 22);
ALTER TABLE users ADD COLUMN remind_events INTEGER NOT NULL DEFAULT 15
    CHECK (remind_events IN (0, 5, 10, 15, 30, 60));
ALTER TABLE users ADD COLUMN remind_courses INTEGER NOT NULL DEFAULT 0
    CHECK (remind_courses IN (0, 5, 10, 15, 30, 60));
