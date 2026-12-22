-- Jetons de renouvellement déjà utilisés, tant que l'autorisation vit : si l'un
-- d'eux revient, l'autorisation tombe (src/oauth/endpoints.rs). Seule
-- l'empreinte SHA-256 est gardée, 90 jours au plus.
--
-- `oauth_grants.previous_refresh_hash` ne gardait que le dernier : la colonne
-- n'est plus lue ni écrite, elle reste pour ne rien réécrire.
CREATE TABLE oauth_refresh_used (
    token_hash TEXT    PRIMARY KEY,
    grant_id   INTEGER NOT NULL REFERENCES oauth_grants (id) ON DELETE CASCADE,
    used_at    INTEGER NOT NULL
);

CREATE INDEX oauth_refresh_used_by_grant ON oauth_refresh_used (grant_id);

INSERT INTO oauth_refresh_used (token_hash, grant_id, used_at)
SELECT previous_refresh_hash, id, coalesce(last_used_at, created_at)
  FROM oauth_grants WHERE previous_refresh_hash IS NOT NULL;
