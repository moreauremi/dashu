# Survol

L'espace de travail des étudiants et des alternants : notes, emploi du temps, tâches et fichiers, rangés par espaces (Perso, École, Entreprise), derrière une seule connexion.

[Le site](https://survol.dev) · [La démo](https://survol.dev/demo) · [L'application](https://app.survol.dev)

- **Notes** : tout se met en forme pendant qu'on écrit, seul ou à plusieurs en direct. Le format enregistré reste du Markdown.
- **Agenda** : l'emploi du temps Pronote, Google ou Outlook, et ses propres événements.
- **Tâches** : un tableau à trois colonnes, avec priorités, échéances et répétitions.
- **Fichiers** : des dossiers, un aperçu, des conversions et des liens de partage.
- **Claude** : un connecteur pour lire et écrire dans son espace depuis Claude.

Survol tient dans **un seul binaire Rust**, avec SQLite. Les pages sont rendues par le serveur, htmx fait le reste. Le nom de code `dashu` reste celui du dépôt, du binaire et des commandes.

## Installer

Sur une machine Linux avec systemd (Debian, Ubuntu, un conteneur Proxmox) :

```bash
curl -fsSL https://raw.githubusercontent.com/moreauremi/dashu/v1/deploy/lxc/install.sh | sudo bash
```

Le script pose ses questions, puis affiche l'adresse et le code d'installation. Pour Docker, une installation à la main ou les réglages : [docs/INSTALLER.md](docs/INSTALLER.md).

## Documentation

| Page | Contenu |
| --- | --- |
| [Fonctions](docs/FONCTIONS.md) | Tout ce que fait l'application, les commandes, les raccourcis |
| [Installer](docs/INSTALLER.md) | Installation, variables, comptes, connexion Google et Microsoft, versions |
| [Serveur](docs/SERVEUR.md) | Proxmox, Tailscale, Cloudflare, mises à jour, fichiers, conversions, sécurité |
| [Sauvegardes](docs/SAUVEGARDES.md) | Jour de panne, restauration, copie hors site |
| [API](docs/API.md) | L'API et le connecteur Claude |
| [Développer](docs/DEVELOPPER.md) | Compiler, tester, choix techniques |
| [Mémoire](docs/MEMOIRE.md) et [atelier](docs/ATELIER.md) | Les outils de Claude autour du projet |
| [Cahier des charges](SPEC.md) et [état](STATUS.md) | Ce qui est prévu, ce qui est fait et vérifié |

## Licence

Survol est à **code source public**, sous la [Business Source License 1.1](LICENSE) (BSL, `BUSL-1.1`) : l'usage et l'auto-hébergement sont gratuits pour tous, particuliers, écoles et entreprises ; la **revente est interdite** (vendre dashu, ou l'installer ou l'héberger contre paiement pour d'autres). Chaque version devient libre, sous licence **AGPL** 3 ou ultérieure, quatre ans après sa sortie. Les versions publiées avant le 19 décembre 2026 restent sous AGPL ([LICENSE-AGPL-3.0](LICENSE-AGPL-3.0)). Ce n'est donc pas un logiciel « open source » au sens de l'OSI tant qu'une version n'a pas atteint sa date de passage.

Les composants d'autres auteurs que dashu embarque (htmx, ProseMirror, pdf.js, Excalidraw et React, icônes Lucide, polices Inter, IBM Plex Mono, Excalifont et Nunito, modèle e5-small, crates Rust) gardent leurs propres licences : voir [LICENCES-TIERS.txt](LICENCES-TIERS.txt).

### Questions fréquentes

- **Puis-je l'héberger moi-même ?** Oui, gratuitement, pour toi, ta famille, ton équipe.
- **Mon école ou mon entreprise peut-elle l'installer pour ses étudiants ou ses salariés ?** Oui, sans payer, tant que l'accès à dashu n'est pas facturé à part (des frais de scolarité ou un salaire ne comptent pas).
- **Puis-je le vendre, ou l'installer ou l'héberger pour d'autres contre paiement ?** Non : c'est la seule chose interdite. Pour un autre arrangement, écrire à l'auteur.
- **Que devient une ancienne version ?** Les versions publiées avant le 19 décembre 2026 restent sous AGPL. Chaque version sous BSL passe sous AGPL quatre ans après sa sortie.
- **Puis-je contribuer ?** Oui, sous condition d'un accord de contribution : voir [CONTRIBUTING.md](CONTRIBUTING.md).
