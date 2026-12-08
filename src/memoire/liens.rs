//! Phase « service » : les `[[liens]]` entre notes.
//!
//! Contiendra l'extraction des liens `[[x]]`, `[[x|libellé]]` et
//! `[[x#titre]]` (blocs de code ignorés, liens vers une note absente permis)
//! et la réécriture des liens entrants quand une note change de slug.
