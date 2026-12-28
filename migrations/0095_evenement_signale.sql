-- Le numéro d'un événement effacé peut resservir : le signalement qui le visait
-- ne désigne plus rien, comme celui d'un compte supprimé (`settings::suppression`).
-- Sinon, l'événement suivant passerait pour déjà signalé.
CREATE TRIGGER events_signales AFTER DELETE ON events BEGIN
    UPDATE signalements SET cible_id = -id WHERE cible_type = 'evenement' AND cible_id = old.id;
END;
