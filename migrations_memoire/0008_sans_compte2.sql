-- Depuis le 16 décembre 2026, un seul compte Claude (compte1). Le dernier
-- relevé du second compte n'a plus de sens sur la page Quota ni dans la ligne
-- de `contexte` : effacé. L'historique (quota_releves), les runs et l'usage
-- gardent leurs étiquettes : c'est du passé.
DELETE FROM quota WHERE compte = 'compte2';
