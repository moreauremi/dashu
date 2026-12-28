-- Tailles d'interface un cran plus petites (28 décembre 2026) : Petite, Normale (rien en base), Grande.
-- Qui avait « small » ou rien passe à la nouvelle Normale (85 %), voulu par Rémi. Qui avait « normal »
-- (100 %) prend « large », désormais 100 %. « large » reste.
UPDATE users SET ui_size = CASE ui_size WHEN 'small' THEN NULL ELSE 'large' END
 WHERE ui_size IN ('small', 'normal');
