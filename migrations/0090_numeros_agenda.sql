-- Un numéro d'agenda ne ressert jamais : un signalement ou un lien de note garde
-- le sien après la suppression de l'agenda. La table n'est pas refaite avec
-- AUTOINCREMENT : ses dates partent en cascade si elle disparaît, et rien
-- d'existant n'a besoin de bouger. Qui ajoute un agenda prend `dernier + 1` ;
-- le déclencheur refuse un numéro déjà donné.
CREATE TABLE calendar_numero (dernier INTEGER NOT NULL);
INSERT INTO calendar_numero (dernier)
    SELECT max(COALESCE((SELECT max(id) FROM calendar_sources), 0),
               COALESCE((SELECT max(source_id) FROM moment_liens), 0),
               COALESCE((SELECT max(cible_id) FROM signalements WHERE cible_type = 'agenda'), 0));
CREATE TRIGGER calendar_sources_numero AFTER INSERT ON calendar_sources
BEGIN
    SELECT RAISE(ABORT, 'numéro d''agenda déjà donné')
     WHERE NEW.id <= (SELECT dernier FROM calendar_numero);
    UPDATE calendar_numero SET dernier = NEW.id;
END;

-- L'agenda laissé au groupe par la personne qui est partie (`groupe::confier`) :
-- effacé à la fin du groupe, au lieu de rester à son propriétaire. Pour ceux
-- d'avant, rien ne dit qui a collé le lien : ils gardent 0, donc rien ne
-- s'efface dans le doute.
ALTER TABLE calendar_sources ADD COLUMN confie INTEGER NOT NULL DEFAULT 0;
