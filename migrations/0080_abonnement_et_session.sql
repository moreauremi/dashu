-- Notifications web : chaque abonnement tient à la session du navigateur qui
-- l'a créé, et s'efface avec elle, d'où que vienne la fin (déconnexion, session
-- coupée d'un autre appareil, mot de passe changé, expiration).
-- Vide : un abonnement d'avant, qui continue de marcher ; il se relie quand son
-- navigateur le renvoie (Réglages › Notifications).
ALTER TABLE push_subscriptions ADD COLUMN session_id TEXT
    REFERENCES sessions (id) ON DELETE CASCADE;
CREATE INDEX push_subscriptions_by_session ON push_subscriptions (session_id)
    WHERE session_id IS NOT NULL;
